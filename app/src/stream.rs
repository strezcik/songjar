//! Plays songs straight from the internet. The audio is kept in memory while it plays and is
//! never written to disk, so listening to something doesn't mean saving it.
use crate::{library::Hit, net, sources::{self, Link}, tools::Tools};
use anyhow::{Context, Result, bail};
use std::{collections::HashMap, io::{self, Read, Seek, SeekFrom}, sync::{Arc, Condvar, Mutex, atomic::{AtomicUsize, Ordering}}, thread, time::{Duration, Instant}};

/// YouTube slows down big requests, so the song is asked for in pieces.
const PIECE: u64 = 1 << 20;
const MAX: u64 = 400 << 20;
const PATIENCE: Duration = Duration::from_secs(25);
/// Links stop working after about six hours.
const FRESH: Duration = Duration::from_secs(4 * 3600);

#[derive(Default)]
struct State { data: Vec<u8>, total: Option<u64>, done: bool, error: Option<String>, cancelled: bool }
#[derive(Default)]
pub struct Stream { s: Mutex<State>, cv: Condvar }

impl Stream {
    /// Starts downloading, and returns as soon as the server has said how long the song is.
    pub fn open(url: &str) -> Result<Arc<Self>> {
        if !url.starts_with("https://") { bail!("only https links can be played") }
        let me = Arc::new(Self::default());
        let (t, url) = (me.clone(), url.to_string());
        thread::spawn(move || {
            let r = t.download(&url);
            let mut s = t.s.lock().unwrap();
            match r { Ok(()) => { s.total = Some(s.data.len() as u64); s.done = true } Err(e) => s.error = Some(format!("{e:#}")) }
            t.cv.notify_all();
        });
        let s = me.cv.wait_timeout_while(me.s.lock().unwrap(), PATIENCE, |s| s.total.is_none() && s.error.is_none()).unwrap().0;
        if let Some(e) = &s.error { bail!("{e}") }
        if s.total.is_none() { bail!("the server didn’t answer") }
        drop(s);
        Ok(me)
    }

    fn download(&self, url: &str) -> Result<()> {
        let (mut pos, mut buf) = (0u64, vec![0u8; 32 * 1024]);
        loop {
            let mut res = net::agent().get(url).header("range", format!("bytes={pos}-{}", pos + PIECE - 1)).call()?;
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
                if pos > MAX { bail!("that file is too big to play without saving it") }
                self.cv.notify_all();
            }
            match total {
                Some(t) if pos >= t => return Ok(()),
                _ if whole => { if total.is_some() { bail!("the connection dropped") } return Ok(()) }
                _ if pos == start => bail!("the connection dropped"),
                _ => {}
            }
        }
    }

    /// Stops the download and wakes anything waiting for more of it.
    pub fn cancel(&self) { self.s.lock().unwrap().cancelled = true; self.cv.notify_all(); }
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
/// Remembers where songs can be streamed from, because finding out takes a few seconds.
#[derive(Default)]
pub struct Links { known: Mutex<HashMap<String, Slot>>, early: AtomicUsize }
impl Links {
    fn slot(&self, h: &Hit) -> Slot { self.known.lock().unwrap().entry(format!("{}:{}", h.source, h.key)).or_default().clone() }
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
    /// Looks a song up before anyone has clicked it. At most two at a time.
    pub fn prepare(&self, h: &Hit, tools: &Tools) {
        if self.early.fetch_add(1, Ordering::SeqCst) < 2 { let _ = self.get(h, tools, true); }
        self.early.fetch_sub(1, Ordering::SeqCst);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn put(st: &Stream, b: &[u8], done: bool) { let mut s = st.s.lock().unwrap(); s.data.extend_from_slice(b); s.done = done; st.cv.notify_all(); }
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
    fn reads_the_length() { assert_eq!((length("bytes 0-99/1234"), length("bytes 0-99/*")), (Some(1234), None)); }
}
