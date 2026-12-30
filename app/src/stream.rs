//! Plays songs straight from the internet. The audio is kept in memory while it plays and is
//! never written to disk, so listening to something doesn't mean saving it.
use crate::{library::Hit, net, sources::{self, Link}, tools::Tools};
use anyhow::{Context, Result, bail};
use std::{collections::{BTreeSet, HashMap, VecDeque}, io::{self, Read, Seek, SeekFrom}, sync::{Arc, Condvar, Mutex, atomic::{AtomicBool, AtomicUsize, Ordering}}, thread, time::{Duration, Instant, SystemTime, UNIX_EPOCH}};

/// YouTube slows down big requests, so the song is asked for in pieces.
const PIECE: u64 = 1 << 20;
/// Songs nobody has clicked yet are fetched in small pieces with long breaks, so that everything
/// else on this connection stays fast: at most this many bytes a second, and never more than a
/// quarter of what the connection can do.
const SMALL: u64 = 256 << 10;
const CALM: f64 = 300_000.0;
const MAX: u64 = 400 << 20;
const PATIENCE: Duration = Duration::from_secs(25);
/// Links stop working after about six hours.
const FRESH: Duration = Duration::from_secs(4 * 3600);

#[derive(Default)]
struct State { data: Vec<u8>, total: Option<u64>, done: bool, error: Option<String>, cancelled: bool }
#[derive(Default)]
pub struct Stream { s: Mutex<State>, cv: Condvar, gentle: AtomicBool, number: usize }

/// How many pieces someone is waiting for right now, and when the next small piece may start.
static URGENT: AtomicUsize = AtomicUsize::new(0);
static NEXT: Mutex<Option<Instant>> = Mutex::new(None);
/// The guesses that are still loading. The newest goes first, because it's the likeliest to be played.
static LOADING: Mutex<BTreeSet<usize>> = Mutex::new(BTreeSet::new());
static COUNT: AtomicUsize = AtomicUsize::new(1);
fn rest(took: Duration, bytes: u64) -> Duration { (took * 3).max(Duration::from_secs_f64(bytes as f64 / CALM).saturating_sub(took)) }
/// One piece of a song. Dropping it lets the others go on, also after an error.
struct Piece { gentle: bool, since: Instant, bytes: u64 }
impl Drop for Piece {
    fn drop(&mut self) {
        if self.gentle { *NEXT.lock().unwrap() = Some(Instant::now() + rest(self.since.elapsed(), self.bytes)) } else { URGENT.fetch_sub(1, Ordering::SeqCst); }
    }
}

impl Stream {
    /// Starts downloading, and returns as soon as the server has said how long the song is.
    pub fn open(url: &str) -> Result<Arc<Self>> {
        let me = Self::begin(url, false)?;
        me.wait()?;
        Ok(me)
    }
    /// Starts downloading and returns at once. `gentle` is for songs nobody is waiting for.
    pub fn begin(url: &str, gentle: bool) -> Result<Arc<Self>> {
        if !url.starts_with("https://") { bail!("only https links can be played") }
        let number = COUNT.fetch_add(1, Ordering::SeqCst);
        if gentle { LOADING.lock().unwrap().insert(number); }
        let me = Arc::new(Self { gentle: gentle.into(), number, ..Default::default() });
        let (t, url) = (me.clone(), url.to_string());
        thread::spawn(move || {
            let r = t.download(&url);
            LOADING.lock().unwrap().remove(&number);
            let mut s = t.s.lock().unwrap();
            match r { Ok(()) if s.cancelled => {} Ok(()) => { s.total = Some(s.data.len() as u64); s.done = true } Err(e) => s.error = Some(format!("{e:#}")) }
            t.cv.notify_all();
        });
        Ok(me)
    }
    /// Someone wants to hear this one now, so it gets the full speed.
    pub fn hurry(&self) { self.gentle.store(false, Ordering::SeqCst) }
    /// Waits until the length of the song is known.
    pub fn wait(&self) -> Result<()> {
        let mut s = self.cv.wait_timeout_while(self.s.lock().unwrap(), PATIENCE, |s| s.total.is_none() && s.error.is_none() && !s.cancelled).unwrap().0;
        if let Some(e) = &s.error { bail!("{e}") }
        if s.total.is_none() { s.cancelled = true; bail!("the server didn’t answer") }
        Ok(())
    }
    /// Waits until the next piece may be fetched. Gives nothing if the song isn't wanted anymore.
    fn piece(&self) -> Option<Piece> {
        loop {
            if self.s.lock().unwrap().cancelled { return None }
            let now = Instant::now();
            if !self.gentle.load(Ordering::SeqCst) { URGENT.fetch_add(1, Ordering::SeqCst); return Some(Piece { gentle: false, since: now, bytes: 0 }) }
            let newest = LOADING.lock().unwrap().last().is_none_or(|n| *n <= self.number);
            let mut next = NEXT.lock().unwrap();
            if newest && URGENT.load(Ordering::SeqCst) == 0 && next.is_none_or(|t| now >= t) {
                // nobody else starts one until this one is done
                *next = Some(now + Duration::from_secs(60));
                return Some(Piece { gentle: true, since: now, bytes: 0 });
            }
            drop(next);
            thread::sleep(Duration::from_millis(40));
        }
    }

    fn download(&self, url: &str) -> Result<()> {
        let (mut pos, mut buf) = (0u64, vec![0u8; 32 * 1024]);
        loop {
            let Some(mut piece) = self.piece() else { return Ok(()) };
            let size = if piece.gentle { SMALL } else { PIECE };
            let mut res = net::agent().get(url).header("range", format!("bytes={pos}-{}", pos + size - 1)).call()?;
            let whole = res.status() != 206;
            if whole && pos > 0 { bail!("the server sent the song from the start again") }
            let total = if whole { res.body().content_length() } else { res.headers().get("content-range").and_then(|v| v.to_str().ok()).and_then(length) };
            if total.is_some_and(|t| t > MAX) { bail!("that file is too big to play without saving it") }
            if let Some(t) = total { self.s.lock().unwrap().total = Some(t); self.cv.notify_all(); }
            let (start, mut body) = (pos, res.body_mut().as_reader());
            loop {
                let n = body.read(&mut buf)?;
                if n == 0 { break }
                let mut s = self.s.lock().unwrap();
                if s.cancelled { return Ok(()) }
                s.data.extend_from_slice(&buf[..n]);
                pos += n as u64;
                piece.bytes += n as u64;
                if pos > MAX { bail!("that file is too big to play without saving it") }
                self.cv.notify_all();
                drop(s);
                // this server only sends whole songs, so reading slowly is the way to be gentle
                if whole && self.gentle.load(Ordering::SeqCst) { thread::sleep(Duration::from_secs_f64(n as f64 / CALM)) }
            }
            match total {
                Some(t) if pos >= t => return Ok(()),
                _ if whole => { if total.is_some() { bail!("the connection dropped") } return Ok(()) }
                _ if pos == start => bail!("the connection dropped"),
                _ => {}
            }
        }
    }

    pub fn usable(&self) -> bool { let s = self.s.lock().unwrap(); s.error.is_none() && !s.cancelled }
    fn size(&self) -> usize { self.s.lock().unwrap().data.len() }
    /// Stops the download and wakes anything waiting for more of it.
    pub fn cancel(&self) { self.s.lock().unwrap().cancelled = true; self.cv.notify_all(); }
    /// All of it has arrived.
    pub fn done(&self) -> bool { self.s.lock().unwrap().done }
    pub fn len(&self) -> u64 { self.s.lock().unwrap().total.unwrap_or(0) }
    /// What went wrong, unless it was stopped on purpose.
    pub fn error(&self) -> Option<String> { let s = self.s.lock().unwrap(); s.error.clone().filter(|_| !s.cancelled) }
}

/// "bytes 0-99/1234" -> 1234
fn length(v: &str) -> Option<u64> { v.rsplit('/').next()?.parse().ok() }

/// Reads a stream like a file, waiting for the parts that haven't arrived yet.
pub struct Reader { pub from: Arc<Stream>, pub pos: u64 }
impl Read for Reader {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        let at = self.pos as usize;
        let mut s = self.from.cv.wait_timeout_while(self.from.s.lock().unwrap(), PATIENCE, |s| at >= s.data.len() && !s.done && s.error.is_none() && !s.cancelled).unwrap().0;
        if s.cancelled { return Err(io::Error::other("stopped")) }
        if at >= s.data.len() {
            if s.done { return Ok(0) }
            let e = s.error.get_or_insert_with(|| "the connection is too slow".into()).clone();
            return Err(io::Error::other(e));
        }
        let n = out.len().min(s.data.len() - at);
        out[..n].copy_from_slice(&s.data[at..at + n]);
        self.pos += n as u64;
        Ok(n)
    }
}
impl Seek for Reader {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let p = match to { SeekFrom::Start(p) => p as i64, SeekFrom::Current(d) => self.pos as i64 + d, SeekFrom::End(d) => self.from.len() as i64 + d };
        if p < 0 { return Err(io::ErrorKind::InvalidInput.into()) }
        self.pos = p as u64;
        Ok(self.pos)
    }
}

type Slot = Arc<Mutex<Option<(Instant, Link)>>>;
/// Songs that are kept ready, and how much memory they may take together.
const READY: usize = 14;
/// How many of them may still be loading. A new guess replaces the oldest one.
const GUESSES: usize = 3;
const ROOM: usize = 100 << 20;
const IDLE: Duration = Duration::from_secs(600);

struct Ready { key: String, stream: Arc<Stream>, since: Instant }
/// Remembers where songs can be streamed from, because finding out takes a few seconds.
#[derive(Default)]
pub struct Links { known: Mutex<HashMap<String, Slot>>, early: AtomicUsize, ready: Mutex<VecDeque<Ready>> }
pub fn key(h: &Hit) -> String { format!("{}:{}", h.source, h.key) }
pub fn seconds() -> f64 { SystemTime::now().duration_since(UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64()) }
impl Links {
    fn slot(&self, h: &Hit) -> Slot { self.known.lock().unwrap().entry(key(h)).or_default().clone() }
    pub fn get(&self, h: &Hit, tools: &Tools, early: bool) -> Result<Link> {
        // holding the lock means a click on a song that is already being looked up just waits for that
        let slot = self.slot(h);
        let mut s = slot.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((t, l)) = &*s && t.elapsed() < FRESH { return Ok(l.clone()) }
        let link = sources::get(&h.source).context("the source of this song isn’t available")?.link(h, tools, early)?;
        *s = Some((Instant::now(), link.clone()));
        Ok(link)
    }
    pub fn forget(&self, h: &Hit) { *self.slot(h).lock().unwrap_or_else(|e| e.into_inner()) = None }
    /// Looks a song up before anyone has clicked it. Returns nothing if there's too much to do already.
    pub fn prepare(&self, h: &Hit, tools: &Tools) -> Option<Link> {
        let link = if self.early.fetch_add(1, Ordering::SeqCst) < 4 { self.get(h, tools, true).ok() } else { None };
        self.early.fetch_sub(1, Ordering::SeqCst);
        link
    }
    /// Fetches a song once its link has opened. All of it, because the decoder looks through the
    /// whole file before the first sound: this is the difference between 1 second and 0.1.
    pub fn load(&self, h: &Hit, link: Link) {
        if self.has(h) { return }
        thread::sleep(Duration::from_secs_f64((link.from - seconds()).clamp(0.0, 30.0)));
        if let Ok(s) = Stream::begin(&link.url, true) { self.keep(key(h), s) }
    }
    fn has(&self, h: &Hit) -> bool { let k = key(h); self.ready.lock().unwrap().iter().any(|r| r.key == k && r.stream.usable()) }
    pub fn keep(&self, key: String, stream: Arc<Stream>) {
        let mut v = self.ready.lock().unwrap();
        v.retain(|r| r.stream.usable());
        if v.iter().any(|r| r.key == key) { return stream.cancel() }
        if !stream.done() && v.iter().filter(|r| !r.stream.done()).count() >= GUESSES && let Some(i) = v.iter().position(|r| !r.stream.done()) { v.remove(i).unwrap().stream.cancel() }
        v.push_back(Ready { key, stream, since: Instant::now() });
        while v.len() > READY || (v.len() > 1 && v.iter().map(|r| r.stream.size()).sum::<usize>() > ROOM) { v.pop_front().unwrap().stream.cancel() }
    }
    /// A song that is ready to play at once.
    pub fn take(&self, h: &Hit) -> Option<Arc<Stream>> {
        let (k, mut v) = (key(h), self.ready.lock().unwrap());
        let i = v.iter().position(|r| r.key == k)?;
        let s = v.remove(i)?.stream;
        s.usable().then_some(s)
    }
    /// The song that was playing: kept for a while if all of it is here, so going back to it is instant.
    pub fn done_with(&self, key: String, s: Arc<Stream>) { if s.done() { self.keep(key, s) } else { s.cancel() } }
    /// Gives the memory of songs nobody played back.
    pub fn tidy(&self) { self.ready.lock().unwrap().retain(|r| { let keep = r.since.elapsed() < IDLE; if !keep { r.stream.cancel() } keep }) }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn put(st: &Stream, b: &[u8], done: bool) { let mut s = st.s.lock().unwrap(); s.data.extend_from_slice(b); s.done = done; if done { s.total = Some(s.data.len() as u64) } st.cv.notify_all(); }
    #[test]
    fn waits_for_data_and_seeks() {
        let st = Arc::new(Stream::default());
        st.s.lock().unwrap().total = Some(6);
        put(&st, b"abc", false);
        let late = st.clone();
        let t = thread::spawn(move || { thread::sleep(Duration::from_millis(60)); put(&late, b"def", true) });
        let mut r = Reader { from: st.clone(), pos: 0 };
        let mut all = String::new();
        r.read_to_string(&mut all).unwrap();
        t.join().unwrap();
        assert_eq!(all, "abcdef");
        assert_eq!(r.seek(SeekFrom::End(-2)).unwrap(), 4);
        let mut two = [0; 2];
        r.read_exact(&mut two).unwrap();
        assert_eq!(&two, b"ef");
        assert!(r.seek(SeekFrom::Current(-99)).is_err());
    }
    #[test]
    fn stopping_wakes_the_reader() {
        let st = Arc::new(Stream::default());
        let other = st.clone();
        let t = thread::spawn(move || Reader { from: other, pos: 0 }.read(&mut [0; 4]).is_err());
        thread::sleep(Duration::from_millis(40));
        st.cancel();
        assert!(t.join().unwrap());
        assert_eq!(st.error(), None);
    }
    #[test]
    fn keeps_songs_ready() {
        let (l, hit) = (Links::default(), |k: usize| Hit { source: "t".into(), key: k.to_string(), ..Default::default() });
        let all: Vec<_> = (0..READY + 2).map(|i| { let s = Arc::new(Stream::default()); put(&s, b"a", true); l.keep(key(&hit(i)), s.clone()); s }).collect();
        assert!(!all[1].usable() && all[2].usable(), "the oldest make room and stop downloading");
        assert!(l.take(&hit(0)).is_none());
        let s = l.take(&hit(5)).unwrap();
        assert!(l.take(&hit(5)).is_none());
        l.done_with(key(&hit(5)), s.clone());
        assert!(l.take(&hit(5)).is_some(), "a whole song is kept");
        let half = Arc::new(Stream::default());
        l.done_with(key(&hit(5)), half.clone());
        assert!(!half.usable(), "half a song isn't kept");
    }
    #[test]
    fn few_guesses_load_at_once() {
        let (l, hit) = (Links::default(), |k: usize| Hit { source: "t".into(), key: k.to_string(), ..Default::default() });
        let all: Vec<_> = (0..GUESSES + 2).map(|i| { let s = Arc::new(Stream::default()); l.keep(key(&hit(i)), s.clone()); s }).collect();
        assert_eq!(all.iter().map(|s| s.usable()).collect::<Vec<_>>(), [false, false, true, true, true]);
    }
    #[test]
    fn guesses_take_turns_and_wait_for_clicks() {
        let guess = || Stream { gentle: true.into(), ..Default::default() };
        let (a, b, click) = (guess(), Arc::new(guess()), Stream::default());
        let one = a.piece().unwrap();
        let c = b.clone();
        let t = thread::spawn(move || c.piece().map(|p| p.gentle));
        thread::sleep(Duration::from_millis(100));
        assert!(!t.is_finished(), "one guess at a time");
        let now = click.piece().unwrap();
        assert!(!now.gentle, "a click never waits");
        drop(one);
        thread::sleep(Duration::from_millis(400));
        assert!(!t.is_finished(), "guesses stop while a click loads");
        b.hurry();
        assert_eq!(t.join().unwrap(), Some(false), "a clicked guess stops waiting");
        drop(now);
        *NEXT.lock().unwrap() = None;
        LOADING.lock().unwrap().insert(7);
        let old = Arc::new(Stream { gentle: true.into(), number: 6, ..Default::default() });
        let o = old.clone();
        let t = thread::spawn(move || o.piece().is_some());
        thread::sleep(Duration::from_millis(150));
        assert!(!t.is_finished(), "the newest guess goes first");
        LOADING.lock().unwrap().remove(&7);
        assert!(t.join().unwrap());
        // slow connection: a quarter of the time. Fast connection: the fixed limit
        assert_eq!(rest(Duration::from_secs(2), SMALL), Duration::from_secs(6));
        assert!(rest(Duration::from_millis(50), 300_000) >= Duration::from_millis(900));
    }
    #[test]
    fn reads_the_length() { assert_eq!((length("bytes 0-99/1234"), length("bytes 0-99/*")), (Some(1234), None)); }
}
