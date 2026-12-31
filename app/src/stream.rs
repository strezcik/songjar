//! Plays songs straight from the internet. The audio is kept in memory while it plays and is
//! never written to disk, so listening to something doesn't mean saving it.
use crate::{library::Hit, net, sources::{self, Link}, tools::Tools};
use anyhow::{Context, Result, bail};
use std::{collections::{HashMap, VecDeque}, io::{self, Read, Seek, SeekFrom}, sync::{Arc, Condvar, Mutex, atomic::{AtomicBool, AtomicUsize, Ordering}}, thread, time::{Duration, Instant, SystemTime, UNIX_EPOCH}};

/// YouTube slows down big requests, so the song is asked for in pieces.
const PIECE: u64 = 1 << 20;
/// Songs nobody has clicked yet are fetched in small pieces with breaks, so that everything else on
/// this connection stays fast. The first piece is also all that is fetched of a song until it's
/// needed: about 12 seconds, enough to start at once while the rest follows.
const SMALL: u64 = 192 << 10;
/// The rest of the song that comes next: at most this many bytes a second.
const CALM: f64 = 300_000.0;
const MAX: u64 = 400 << 20;
const PATIENCE: Duration = Duration::from_secs(25);
/// Links stop working after about six hours.
const FRESH: Duration = Duration::from_secs(4 * 3600);

/// How often a song gets a new link when the server refuses to send the rest of it.
const RENEW: u32 = 2;

/// `have` lists the parts that are here (start, end), in order and never touching each other.
/// `want` is where to go on loading: jumping ahead in a song moves it.
#[derive(Default)]
struct State { data: Vec<u8>, have: Vec<(u64, u64)>, want: u64, jumps: u32, total: Option<u64>, done: bool, error: Option<String>, cancelled: bool }
impl State {
    fn size(&self) -> u64 { self.have.iter().map(|(a, b)| b - a).sum() }
    /// Up to where everything from `at` on is here.
    fn end(&self, at: u64) -> u64 { self.have.iter().find(|(a, b)| (*a..*b).contains(&at)).map_or(at, |r| r.1) }
    fn put(&mut self, at: u64, b: &[u8]) {
        let end = at + b.len() as u64;
        if self.data.len() < end as usize { self.data.resize(end as usize, 0) }
        self.data[at as usize..end as usize].copy_from_slice(b);
        let (mut a, mut z) = (at, end);
        self.have.retain(|r| { let apart = r.1 < a || r.0 > z; if !apart { (a, z) = (a.min(r.0), z.max(r.1)) } apart });
        self.have.push((a, z));
        self.have.sort_unstable();
    }
    /// The next missing part: first from `want` on, then whatever was left out before it.
    fn gap(&self) -> Option<(u64, u64)> {
        let total = self.total.unwrap_or(u64::MAX);
        let at = Some(self.end(self.want)).filter(|p| *p < total).unwrap_or_else(|| self.end(0));
        (at < total).then(|| (at, self.have.iter().map(|r| r.0).find(|a| *a > at).unwrap_or(total)))
    }
}
/// Asks for a new link to the same song. It is told whether nobody is waiting for the song.
pub type Renew = Box<dyn Fn(bool) -> Result<Link> + Send>;
#[derive(Default)]
pub struct Stream { s: Mutex<State>, cv: Condvar, gentle: AtomicBool, hold: AtomicBool }

/// How many pieces someone is waiting for right now.
static URGENT: AtomicUsize = AtomicUsize::new(0);
/// When the next small piece may start. The first slot is for the rest of a song, the others for beginnings.
static SLOTS: Mutex<[Option<Instant>; 4]> = Mutex::new([None; 4]);
/// Each slot is busy for a quarter of the time at most. `took` is only the transfer: a server that
/// thinks for a while doesn't keep the connection busy.
fn pause(slot: usize, took: Duration, bytes: u64) -> Duration {
    (took * 3).max(if slot == 0 { Duration::from_secs_f64(bytes as f64 / CALM) } else { Duration::ZERO })
}
/// One piece of a song. Dropping it lets the others go on, also after an error.
struct Piece { slot: Option<usize>, since: Instant, bytes: u64 }
impl Drop for Piece {
    fn drop(&mut self) {
        match self.slot {
            Some(i) => SLOTS.lock().unwrap()[i] = Some(Instant::now() + pause(i, self.since.elapsed(), self.bytes)),
            None => { URGENT.fetch_sub(1, Ordering::SeqCst); }
        }
    }
}

impl Stream {
    /// Only some parts of a file, for tests.
    #[cfg(test)]
    pub fn of(b: &[u8], parts: &[(usize, usize)]) -> Arc<Self> {
        let mut s = State { total: Some(b.len() as u64), ..Default::default() };
        for (x, y) in parts { s.put(*x as u64, &b[*x..*y]) }
        Arc::new(Self { s: Mutex::new(s), ..Default::default() })
    }
    /// Starts downloading, and returns as soon as the server has said how long the song is.
    pub fn open(url: &str, renew: Renew) -> Result<Arc<Self>> {
        let me = Self::begin(url, false, renew)?;
        me.wait()?;
        Ok(me)
    }
    /// Starts downloading and returns at once. `gentle` is for songs nobody is waiting for: only
    /// their beginning is fetched, until `hurry` or `rest` is called.
    pub fn begin(url: &str, gentle: bool, renew: Renew) -> Result<Arc<Self>> {
        if !url.starts_with("https://") { bail!("only https links can be played") }
        let me = Arc::new(Self { gentle: gentle.into(), hold: gentle.into(), ..Default::default() });
        let (t, url) = (me.clone(), url.to_string());
        thread::spawn(move || {
            let r = t.download(url, &renew);
            let mut s = t.s.lock().unwrap();
            match r { Ok(()) if s.cancelled => {} Ok(()) => { s.total = Some(s.data.len() as u64); s.done = true } Err(e) => s.error = Some(format!("{e:#}")) }
            t.cv.notify_all();
        });
        Ok(me)
    }
    /// Someone wants to hear this one now, so it gets the full speed.
    pub fn hurry(&self) { self.gentle.store(false, Ordering::SeqCst); self.cv.notify_all(); }
    /// It plays soon, so the rest is fetched too, still gently.
    pub fn rest(&self) {
        self.hold.store(false, Ordering::SeqCst);
        self.cv.notify_all();
    }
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
            let s = self.s.lock().unwrap();
            if s.cancelled { return None }
            let (now, hold) = (Instant::now(), self.hold.load(Ordering::SeqCst));
            if !self.gentle.load(Ordering::SeqCst) { URGENT.fetch_add(1, Ordering::SeqCst); return Some(Piece { slot: None, since: now, bytes: 0 }) }
            if hold && s.size() >= SMALL {
                drop(self.cv.wait_timeout(s, Duration::from_millis(500)).unwrap());
                continue;
            }
            drop(s);
            let mut slots = SLOTS.lock().unwrap();
            let mine = if hold { 1..slots.len() } else { 0..1 };
            if URGENT.load(Ordering::SeqCst) == 0 && let Some(i) = mine.into_iter().find(|i| slots[*i].is_none_or(|t| now >= t)) {
                // nobody else gets this slot until the piece is here
                slots[i] = Some(now + Duration::from_secs(60));
                return Some(Piece { slot: Some(i), since: now, bytes: 0 });
            }
            drop(slots);
            thread::sleep(Duration::from_millis(40));
        }
    }

    /// Loads the whole song. YouTube sometimes refuses the rest of a song that has already started.
    /// Then it goes on where it was with a new link, twice at most.
    fn download(&self, mut url: String, renew: &Renew) -> Result<()> {
        let mut tries = 0;
        loop {
            let Err(e) = self.fetch(&url) else { return Ok(()) };
            // a guess isn't worth asking again, and a server without an answer to the first question won't get better
            if tries >= RENEW || self.hold.load(Ordering::SeqCst) || self.s.lock().unwrap().size() == 0 { return Err(e) }
            if !self.sleep(Duration::from_secs(4 * tries as u64)) { return Ok(()) }
            tries += 1;
            let link = renew(self.gentle.load(Ordering::SeqCst)).map_err(|_| e)?;
            if !self.sleep(Duration::from_secs_f64((link.from - seconds()).clamp(0.0, 30.0))) { return Ok(()) }
            url = link.url;
        }
    }
    /// Says false if the song was stopped in the meantime.
    fn sleep(&self, d: Duration) -> bool { !self.cv.wait_timeout_while(self.s.lock().unwrap(), d, |s| !s.cancelled).unwrap().0.cancelled }

    fn fetch(&self, url: &str) -> Result<()> {
        let mut buf = vec![0u8; 32 * 1024];
        loop {
            if self.s.lock().unwrap().gap().is_none() { return Ok(()) }
            let Some(mut piece) = self.piece() else { return Ok(()) };
            let (Some((start, end)), jumps) = ({ let s = self.s.lock().unwrap(); (s.gap(), s.jumps) }) else { return Ok(()) };
            let size = if piece.slot.is_some() { SMALL } else { PIECE };
            let mut res = net::agent().get(url).header("range", format!("bytes={start}-{}", (start + size).min(end) - 1)).call()?;
            let whole = res.status() != 206;
            if whole && start > 0 { bail!("the server sent the song from the start again") }
            let total = if whole { res.body().content_length() } else { res.headers().get("content-range").and_then(|v| v.to_str().ok()).and_then(length) };
            if total.is_some_and(|t| t > MAX) { bail!("that file is too big to play without saving it") }
            if let Some(t) = total {
                let mut s = self.s.lock().unwrap();
                if s.total.is_some_and(|old| old != t) { bail!("the server sent a different file") }
                s.total = Some(t);
                self.cv.notify_all();
            }
            piece.since = Instant::now();
            let (mut pos, mut body) = (start, res.body_mut().as_reader());
            loop {
                let n = body.read(&mut buf)?;
                if n == 0 { break }
                let mut s = self.s.lock().unwrap();
                if s.cancelled { return Ok(()) }
                s.put(pos, &buf[..n]);
                pos += n as u64;
                piece.bytes += n as u64;
                if pos > MAX { bail!("that file is too big to play without saving it") }
                self.cv.notify_all();
                // someone jumped to another place, so that comes first
                if s.jumps != jumps && !whole { break }
                drop(s);
                // this server only sends whole songs, so reading slowly is the way to be gentle
                if whole && self.gentle.load(Ordering::SeqCst) { thread::sleep(Duration::from_secs_f64(n as f64 / CALM)) }
            }
            if whole { if total.is_some_and(|t| pos < t) { bail!("the connection dropped") } return Ok(()) }
            if pos == start { bail!("the connection dropped") }
        }
    }

    /// Loads from this byte on first.
    pub fn go(&self, at: u64) { let mut s = self.s.lock().unwrap(); if s.end(at) == at { s.jumps += 1 } s.want = at; }
    /// Everything between these two is here.
    pub fn has(&self, from: u64, to: u64) -> bool { let s = self.s.lock().unwrap(); s.done || s.end(from) >= to }
    /// Where in the file the sound at `secs` is, if the file has a list of its parts at its start.
    pub fn place(&self, secs: f64) -> Option<Place> { let s = self.s.lock().unwrap(); place(&s.data[..s.end(0) as usize], secs) }

    pub fn usable(&self) -> bool { let s = self.s.lock().unwrap(); s.error.is_none() && !s.cancelled }
    fn size(&self) -> usize { self.s.lock().unwrap().data.len() }
    /// Enough is here to start it without waiting.
    pub fn begun(&self) -> bool { let s = self.s.lock().unwrap(); s.done || s.end(0) >= SMALL }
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

/// A part of an MP4 file: where the list of parts ends, where this one starts and ends, and its time in seconds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place { pub head: u64, pub from: u64, pub to: u64, pub at: f64 }
/// YouTube's files are cut into parts of a few seconds, with a list ("sidx") at the start that says how long each is.
fn place(b: &[u8], secs: f64) -> Option<Place> {
    let n = |at: usize, len: usize| b.get(at..at + len).map(|v| v.iter().fold(0u64, |a, x| a << 8 | *x as u64));
    let mut p = 0;
    while b.get(p + 4..p + 8)? != b"sidx" { let len = n(p, 4)? as usize; if len < 8 { return None } p += len }
    let (head, wide) = (p as u64 + n(p, 4)?, *b.get(p + 8)? > 0);
    let scale = n(p + 16, 4)? as f64;
    let (first, count) = if wide { (n(p + 28, 8)?, p + 38) } else { (n(p + 24, 4)?, p + 30) };
    let (mut from, mut at) = (head + first, 0.0);
    if first > 0 || scale == 0.0 { return None }
    for i in 0..n(count, 2)? as usize {
        let (size, time) = (n(count + 2 + i * 12, 4)?, n(count + 6 + i * 12, 4)? as f64 / scale);
        // the top bit means it points to another list
        if size >> 31 > 0 { return None }
        if secs < at + time { return Some(Place { head, from, to: from + size, at }) }
        (from, at) = (from + size, at + time);
    }
    None
}

/// Reads a stream like a file, waiting for the parts that haven't arrived yet.
/// With `skip` (a, b) the file seems to go on at byte `b` right after byte `a`.
pub struct Reader { pub from: Arc<Stream>, pub pos: u64, pub skip: Option<(u64, u64)> }
impl Reader {
    pub fn new(from: Arc<Stream>, skip: Option<(u64, u64)>) -> Self { Self { from, pos: 0, skip } }
    pub fn len(&self) -> u64 { self.from.len() - self.skip.map_or(0, |(a, b)| b - a) }
}
impl Read for Reader {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        let (at, most) = match self.skip { Some((a, _)) if self.pos < a => (self.pos, (a - self.pos) as usize), Some((a, b)) => (self.pos - a + b, usize::MAX), None => (self.pos, usize::MAX) };
        let mut s = self.from.cv.wait_timeout_while(self.from.s.lock().unwrap(), PATIENCE, |s| s.end(at) == at && !s.done && s.error.is_none() && !s.cancelled).unwrap().0;
        let end = s.end(at);
        // what is here already still plays, so a stopped song can fade out
        if s.cancelled && end == at { return Err(io::Error::other("stopped")) }
        if end == at {
            if s.done { return Ok(0) }
            let e = s.error.get_or_insert_with(|| "the connection is too slow".into()).clone();
            return Err(io::Error::other(e));
        }
        let (at, n) = (at as usize, out.len().min((end - at) as usize).min(most));
        out[..n].copy_from_slice(&s.data[at..at + n]);
        self.pos += n as u64;
        Ok(n)
    }
}
impl Seek for Reader {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let p = match to { SeekFrom::Start(p) => p as i64, SeekFrom::Current(d) => self.pos as i64 + d, SeekFrom::End(d) => self.len() as i64 + d };
        if p < 0 { return Err(io::ErrorKind::InvalidInput.into()) }
        self.pos = p as u64;
        Ok(self.pos)
    }
}

type Slot = Arc<Mutex<Option<(Instant, Link)>>>;
/// Songs that are kept ready, and how much memory they may take together.
const READY: usize = 80;
const ROOM: usize = 60 << 20;
const IDLE: Duration = Duration::from_secs(3600);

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
        let link = if self.early.fetch_add(1, Ordering::SeqCst) < 6 { self.get(h, tools, true).ok() } else { None };
        self.early.fetch_sub(1, Ordering::SeqCst);
        link
    }
    /// Fetches the beginning of a song once its link has opened.
    pub fn load(&self, h: &Hit, link: Link, renew: Renew) {
        if self.has(h) { return }
        thread::sleep(Duration::from_secs_f64((link.from - seconds()).clamp(0.0, 30.0)));
        if let Ok(s) = Stream::begin(&link.url, true, renew) { self.keep(key(h), s) }
    }
    fn has(&self, h: &Hit) -> bool { let k = key(h); self.ready.lock().unwrap().iter().any(|r| r.key == k && r.stream.usable()) }
    pub fn keep(&self, key: String, stream: Arc<Stream>) {
        let mut v = self.ready.lock().unwrap();
        v.retain(|r| r.stream.usable());
        if v.iter().any(|r| r.key == key) { return stream.cancel() }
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
    fn put(st: &Stream, b: &[u8], done: bool) { let mut s = st.s.lock().unwrap(); let at = s.end(0); s.put(at, b); s.done = done; if done { s.total = Some(at + b.len() as u64) } st.cv.notify_all(); }
    #[test]
    fn waits_for_data_and_seeks() {
        let st = Arc::new(Stream::default());
        st.s.lock().unwrap().total = Some(6);
        put(&st, b"abc", false);
        let late = st.clone();
        let t = thread::spawn(move || { thread::sleep(Duration::from_millis(60)); put(&late, b"def", true) });
        let mut r = Reader::new(st.clone(), None);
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
        let t = thread::spawn(move || Reader::new(other, None).read(&mut [0; 4]).is_err());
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
    fn guesses_wait_for_clicks() {
        let guess = |hold: bool| Arc::new(Stream { gentle: true.into(), hold: hold.into(), ..Default::default() });
        let ask = |s: &Arc<Stream>| { let s = s.clone(); let t = thread::spawn(move || s.piece().map(|p| p.slot)); thread::sleep(Duration::from_millis(120)); t };
        let first: Vec<_> = (0..3).map(|_| guess(true).piece().unwrap()).collect();
        assert_eq!(first.iter().map(|p| p.slot).collect::<Vec<_>>(), [Some(1), Some(2), Some(3)]);
        let fourth = guess(true);
        let t = ask(&fourth);
        assert!(!t.is_finished(), "three beginnings at a time");
        let click = Stream::default().piece().unwrap();
        assert_eq!(click.slot, None, "a click never waits");
        drop(first);
        thread::sleep(Duration::from_millis(500));
        assert!(!t.is_finished(), "guesses stop while a click loads");
        fourth.hurry();
        assert_eq!(t.join().unwrap(), Some(None), "a clicked guess stops waiting");
        drop(click);
        // only the beginning is fetched until the song is needed
        let head = guess(true);
        put(&head, &vec![0; SMALL as usize], false);
        let t = ask(&head);
        assert!(!t.is_finished(), "the beginning is enough for now");
        head.rest();
        assert_eq!(t.join().unwrap(), Some(Some(0)), "the rest comes gently");
        // slow connection: a quarter of the time. Fast connection: the fixed limit
        assert_eq!((pause(0, Duration::from_secs(2), SMALL), pause(2, Duration::from_secs(1), SMALL)), (Duration::from_secs(6), Duration::from_secs(3)));
        assert_eq!(pause(0, Duration::from_millis(50), 300_000), Duration::from_secs(1));
    }
    #[test]
    fn loads_what_is_needed_first() {
        let mut s = State { total: Some(100), ..Default::default() };
        s.put(0, &[1; 20]);
        assert_eq!(s.gap(), Some((20, 100)));
        s.want = 60;
        assert_eq!(s.gap(), Some((60, 100)));
        s.put(60, &[3; 40]);
        assert_eq!((s.gap(), s.end(0), s.end(70), s.size()), (Some((20, 60)), 20, 100, 60), "then what was left out");
        s.put(20, &[2; 40]);
        assert_eq!((s.gap(), s.have.clone()), (None, vec![(0, 100)]));
        // the start, and then straight on from byte 60
        let st = Arc::new(Stream { s: Mutex::new(s), ..Default::default() });
        st.s.lock().unwrap().done = true;
        let (mut r, mut all) = (Reader::new(st, Some((10, 60))), vec![]);
        r.read_to_end(&mut all).unwrap();
        assert_eq!((r.len(), all), (50, [[1; 10].as_slice(), &[3; 40]].concat()));
    }
    #[test]
    fn finds_a_place_in_the_file() {
        let mut b = [0, 0, 0, 12].to_vec(); b.extend(b"ftypabcd");
        b.extend([0, 0, 0, 56]); b.extend(b"sidx"); b.extend([0; 4]); b.extend(1u32.to_be_bytes()); b.extend(10u32.to_be_bytes()); b.extend([0; 8]); b.extend([0, 0, 0, 2]);
        for (size, time) in [(500u32, 100u32), (700, 50)] { b.extend(size.to_be_bytes()); b.extend(time.to_be_bytes()); b.extend([0; 4]) }
        assert_eq!(place(&b, 3.0), Some(Place { head: 68, from: 68, to: 568, at: 0.0 }));
        assert_eq!(place(&b, 12.0), Some(Place { head: 68, from: 568, to: 1268, at: 10.0 }));
        assert_eq!((place(&b, 16.0), place(&b[..40], 3.0), place(b"ID3 something else entirely", 3.0)), (None, None, None));
    }
    /// A small server that refuses the rest of a song on the old link, like YouTube does now and then.
    #[test]
    fn goes_on_with_a_new_link() {
        use std::io::{BufRead, BufReader, Write};
        let song: Vec<u8> = (0..3_000_000u32).map(|i| (i % 251) as u8).collect();
        let (server, copy) = (std::net::TcpListener::bind("127.0.0.1:0").unwrap(), song.clone());
        let at = format!("http://{}", server.local_addr().unwrap());
        thread::spawn(move || for c in server.incoming() {
            let mut c = c.unwrap();
            let lines: Vec<String> = BufReader::new(c.try_clone().unwrap()).lines().map(|l| l.unwrap()).take_while(|l| !l.is_empty()).collect();
            let range = lines.iter().find_map(|l| l.to_lowercase().strip_prefix("range: bytes=").map(str::to_string)).unwrap();
            let (a, b) = range.split_once('-').unwrap();
            let (a, b) = (a.parse::<usize>().unwrap(), b.parse::<usize>().unwrap().min(copy.len() - 1));
            if lines[0].contains("/old") && a > 0 { let _ = c.write_all(b"HTTP/1.1 403 Forbidden\r\ncontent-length: 0\r\nconnection: close\r\n\r\n"); continue }
            let _ = write!(c, "HTTP/1.1 206 Partial Content\r\ncontent-range: bytes {a}-{b}/{}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n", copy.len(), b - a + 1);
            let _ = c.write_all(&copy[a..=b]);
        });
        let (asked, new) = (Arc::new(AtomicUsize::new(0)), format!("{at}/new"));
        let n = asked.clone();
        let renew: Renew = Box::new(move |_| { n.fetch_add(1, Ordering::SeqCst); Ok(Link { url: new.clone(), from: 0.0 }) });
        let st = Stream::default();
        st.download(format!("{at}/old"), &renew).unwrap();
        assert!(st.s.lock().unwrap().data == song, "nothing is missing or doubled");
        assert_eq!(asked.load(Ordering::SeqCst), 1);
        // when the new links are refused as well, it stops asking
        let (n, old) = (asked.clone(), format!("{at}/old"));
        let renew: Renew = Box::new(move |_| { n.fetch_add(1, Ordering::SeqCst); Ok(Link { url: old.clone(), from: 0.0 }) });
        assert!(Stream::default().download(format!("{at}/old"), &renew).unwrap_err().to_string().contains("403"));
        assert_eq!(asked.load(Ordering::SeqCst), 1 + RENEW as usize);
    }
    #[test]
    fn reads_the_length() { assert_eq!((length("bytes 0-99/1234"), length("bytes 0-99/*")), (Some(1234), None)); }
}
