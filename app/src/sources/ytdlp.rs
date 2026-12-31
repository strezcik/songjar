//! Finds the audio of YouTube songs with yt-dlp, the program inside spotDL.
//! Four copies are kept running while they're needed: one for songs that were clicked, and three that
//! look songs up early, so a click never has to wait behind a guess.
use super::{Link, spotdl::quiet};
use crate::tools::Paths;
use anyhow::{Context, Result, bail};
use std::{fs, io::{BufRead, BufReader, Read, Write}, path::PathBuf, process::{Child, ChildStdin, Command, Stdio}, sync::{Mutex, MutexGuard, mpsc::{Receiver, Sender, channel}}, thread, time::{Duration, Instant}};

const LIMIT: Duration = Duration::from_secs(45);
const IDLE: Duration = Duration::from_secs(300);

struct Helper { child: Child, ask: ChildStdin, said: Receiver<String>, exe: PathBuf, used: Instant }
/// yt-dlp also stops by itself when Songjar closes, because its input ends.
impl Drop for Helper { fn drop(&mut self) { let _ = self.child.kill(); let _ = self.child.wait(); } }

static HELPERS: [Mutex<Option<Helper>>; 4] = [const { Mutex::new(None) }; 4];
fn helper(early: bool) -> MutexGuard<'static, Option<Helper>> {
    if early { for h in &HELPERS[1..3] { if let Ok(h) = h.try_lock() { return h } } }
    HELPERS[if early { 3 } else { 0 }].lock().unwrap_or_else(|e| e.into_inner())
}

/// Each new version of YouTube's player leaves a file of about 5 MB behind. The newest three stay.
fn clean(dir: PathBuf) {
    let mut v: Vec<_> = fs::read_dir(dir).into_iter().flatten().flatten().filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path()))).collect();
    v.sort();
    for (_, p) in v.iter().rev().skip(3) { let _ = fs::remove_file(p); }
}

fn listen(from: impl Read + Send + 'static, to: Sender<String>) {
    thread::spawn(move || {
        let (mut from, mut line) = (BufReader::new(from), vec![]);
        while from.read_until(b'\n', &mut line).is_ok_and(|n| n > 0) {
            if to.send(String::from_utf8_lossy(&line).trim().to_string()).is_err() { return }
            line.clear();
        }
    });
}

fn start(t: &Paths) -> Result<Helper> {
    let plugins = t.bin.join("plugins");
    let dir = plugins.join("songjar/yt_dlp_plugins/extractor");
    fs::create_dir_all(&dir)?;
    fs::write(dir.join("songjar.py"), include_str!("ytdlp_plugin.py"))?;
    clean(t.bin.join("cache/challenge-solver"));
    let mut cmd = Command::new(&t.ytdlp);
    cmd.args(["--ignore-config", "--no-warnings", "--ignore-errors", "--lazy-playlist"]).arg("--plugin-dirs").arg(plugins).arg("--cache-dir").arg(t.bin.join("cache"))
        .arg("--js-runtimes").arg(format!("deno:{}", t.bin.join(if cfg!(windows) { "deno.exe" } else { "deno" }).display()))
        // the audio is one plain file, so there's no need to look at the lists for live video
        .args(["--extractor-args", "youtube:skip=hls,dash", "-f", "140/bestaudio[ext=m4a]", "--print", "%(id)s %(available_at)s %(urls)s", "songjar:ask"])
        .env("PYTHONIOENCODING", "utf-8").env("PYTHONUNBUFFERED", "1").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    quiet(&mut cmd);
    let mut child = cmd.spawn().context("couldn't start yt-dlp")?;
    let (tx, said) = channel();
    listen(child.stdout.take().context("no output")?, tx.clone());
    listen(child.stderr.take().context("no output")?, tx);
    let ask = child.stdin.take().context("no input")?;
    Ok(Helper { child, ask, said, exe: t.ytdlp.clone(), used: Instant::now() })
}

fn running<'a>(h: &'a mut Option<Helper>, t: &Paths) -> Result<&'a mut Helper> {
    // started again if it stopped, or if a newer version has been downloaded
    if h.as_mut().is_some_and(|h| h.exe != t.ytdlp || h.child.try_wait().map_or(true, |s| s.is_some())) { *h = None }
    if h.is_none() { *h = Some(start(t)?) }
    let h = h.as_mut().unwrap();
    h.used = Instant::now();
    Ok(h)
}

/// Starts the helpers ahead of time. One that is busy is running already.
pub fn warm(t: &Paths) { for h in &HELPERS { if let Ok(mut h) = h.try_lock() { let _ = running(&mut h, t); } } }

pub fn link(t: &Paths, key: &str, early: bool) -> Result<Link> {
    let mut slot = helper(early);
    let h = running(&mut slot, t)?;
    while h.said.try_recv().is_ok() {}
    let asked = writeln!(h.ask, "{key}").and_then(|_| h.ask.flush());
    let start = Instant::now();
    while asked.is_ok() {
        let Ok(line) = h.said.recv_timeout(LIMIT.saturating_sub(start.elapsed())) else { break };
        match answer(&line, key) { Some(Ok(l)) => return Ok(l), Some(Err(why)) => bail!("YouTube wouldn’t play it: {why}"), None => {} }
    }
    // it stopped or got stuck, so the next song gets a new one
    *slot = None;
    bail!("YouTube took too long to answer")
}

fn answer(line: &str, key: &str) -> Option<Result<Link, String>> {
    if let Some(e) = line.strip_prefix("ERROR:") {
        let e = e.trim().trim_start_matches("[youtube]").trim_start();
        return Some(Err(e.strip_prefix(key).unwrap_or(e).trim_start_matches(':').trim().chars().take(160).collect()));
    }
    // "NA" instead of a time means it can be played at once
    let (from, url) = line.strip_prefix(key)?.trim().split_once(' ')?;
    url.starts_with("https://").then(|| Ok(Link { url: url.into(), from: from.parse::<f64>().unwrap_or(0.0) }))
}

/// Closes helpers nobody has needed for a while, to give their memory back.
pub fn tidy() {
    for h in &HELPERS { if let Ok(mut h) = h.try_lock() && h.as_ref().is_some_and(|h| h.used.elapsed() > IDLE) { *h = None } }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn understands_answers() {
        assert_eq!(answer("abc 1798599397 https://x/y", "abc"), Some(Ok(Link { url: "https://x/y".into(), from: 1798599397.0 })));
        assert_eq!(answer("abc NA https://x/y", "abc"), Some(Ok(Link { url: "https://x/y".into(), from: 0.0 })));
        assert_eq!(answer("old NA https://x/y", "abc"), None);
        assert_eq!(answer("ERROR: [youtube] abc: This video is unavailable", "abc"), Some(Err("This video is unavailable".into())));
        assert_eq!(answer("[download] Downloading item 1", "abc"), None);
    }
}
