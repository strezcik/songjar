//! The queue that saves songs to disk, two at a time.
use crate::{App, sources, tags};
use anyhow::{Context, Result};
use serde::Serialize;
use std::{collections::{HashSet, VecDeque}, fs, path::{Path, PathBuf}, sync::{Arc, Condvar, Mutex}, thread};

#[derive(Default)]
struct Queue { waiting: VecDeque<i64>, busy: HashSet<i64> }
#[derive(Default)]
pub struct Jobs { q: Mutex<Queue>, cv: Condvar }

#[derive(Clone, Serialize)]
pub struct Job { pub id: i64, pub state: &'static str, pub error: Option<String>, pub secs: Option<u32> }
impl Job { fn new(id: i64, state: &'static str) -> Self { Self { id, state, error: None, secs: None } } }

impl Jobs {
    /// `now` puts the songs at the front of the queue, because someone is waiting to hear them.
    pub fn add(&self, app: &App, ids: &[i64], now: bool) {
        let mut q = self.q.lock().unwrap();
        for &id in ids {
            if q.busy.contains(&id) { continue }
            if now { q.waiting.retain(|x| *x != id); q.waiting.push_front(id) }
            else if !q.waiting.contains(&id) { q.waiting.push_back(id) } else { continue }
            app.emit("job", Job::new(id, "waiting"));
        }
        self.cv.notify_all();
    }
    pub fn cancel(&self, id: i64) { self.q.lock().unwrap().waiting.retain(|x| *x != id) }
    pub fn list(&self) -> Vec<Job> {
        let q = self.q.lock().unwrap();
        q.busy.iter().map(|&id| Job::new(id, "saving")).chain(q.waiting.iter().map(|&id| Job::new(id, "waiting"))).collect()
    }
    fn next(&self) -> i64 {
        let mut q = self.q.lock().unwrap();
        loop {
            if let Some(id) = q.waiting.pop_front() { q.busy.insert(id); return id }
            q = self.cv.wait(q).unwrap();
        }
    }
}

pub fn start(app: Arc<App>) {
    for _ in 0..2 {
        let app = app.clone();
        thread::spawn(move || loop {
            let id = app.jobs.next();
            app.emit("job", Job::new(id, "saving"));
            let r = save(&app, id);
            app.jobs.q.lock().unwrap().busy.remove(&id);
            app.emit("job", match r {
                Ok(secs) => Job { secs: Some(secs), ..Job::new(id, "saved") },
                Err(e) => Job { error: Some(format!("{e:#}")), ..Job::new(id, "failed") },
            });
        });
    }
}

fn save(app: &App, id: i64) -> Result<u32> {
    let s = app.lib.song(id)?.context("that song was removed")?;
    if s.path.as_ref().is_some_and(|p| Path::new(p).exists()) { return Ok(s.hit.secs) }
    let src = sources::get(&s.hit.source).context("the source of this song isn’t available")?;
    let tmp = app.dir.join("tmp").join(id.to_string());
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(&tmp)?;
    let done = (|| {
        let file = src.fetch(&s.hit, &tmp, &app.tools)?;
        let art = Some(&s.hit.cover).filter(|c| c.starts_with("https://"))
            .and_then(|c| crate::net::agent().get(c).call().ok()).and_then(|mut r| r.body_mut().read_to_vec().ok());
        // some formats can't hold tags; the song still plays, so that isn't a failure
        let secs = tags::write(&file, &s.hit, art).unwrap_or(s.hit.secs);
        let dest = place(&app.settings.lock().unwrap().music_dir, &s.hit.artist, &s.hit.title, &file)?;
        if app.lib.song(id)?.is_none() { let _ = fs::remove_file(&dest); anyhow::bail!("that song was removed") }
        app.lib.set_path(id, Some(&dest.to_string_lossy()))?;
        app.lib.set_secs(id, secs)?;
        Ok(secs)
    })();
    let _ = fs::remove_dir_all(&tmp);
    done
}

/// Moves the file to "Artist/Title.mp3", never over an existing one.
fn place(music: &Path, artist: &str, title: &str, file: &Path) -> Result<PathBuf> {
    let dir = music.join(clean(artist, "Unknown artist"));
    fs::create_dir_all(&dir).with_context(|| format!("can’t write to {}", music.display()))?;
    let ext = file.extension().unwrap_or_default().to_string_lossy();
    let name = clean(title, "Untitled");
    let dest = (1..).map(|n| dir.join(if n == 1 { format!("{name}.{ext}") } else { format!("{name} ({n}).{ext}") })).find(|p| !p.exists()).unwrap();
    // renaming doesn't work from one drive to another
    if fs::rename(file, &dest).is_err() { fs::copy(file, &dest)?; }
    Ok(dest)
}

/// Makes text safe to use as a file name on Windows, macOS and Linux.
pub fn clean(s: &str, empty: &str) -> String {
    let t: String = s.chars().map(|c| if c.is_control() || r#"<>:"/\|?*"#.contains(c) { '_' } else { c }).take(80).collect();
    let t = t.trim().trim_matches('.').trim();
    let stem = t.split('.').next().unwrap_or("").trim_end().to_ascii_uppercase();
    let reserved = ["CON", "PRN", "AUX", "NUL"].contains(&stem.as_str())
        || (stem.len() == 4 && (stem.starts_with("COM") || stem.starts_with("LPT")) && stem.ends_with(|c: char| c.is_ascii_digit()));
    if t.is_empty() { empty.into() } else if reserved { format!("_{t}") } else { t.into() }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn safe_names() {
        assert_eq!(clean("AC/DC", "x"), "AC_DC");
        assert_eq!(clean("..", "x"), "x");
        assert_eq!(clean("../../etc", "x"), "_.._etc");
        assert_eq!(clean("con", "x"), "_con");
        assert_eq!(clean("Mr. Blue Sky...", "x"), "Mr. Blue Sky");
        assert_eq!(clean("Björk ♥", "x"), "Björk ♥");
    }
    #[test]
    fn never_overwrites() {
        let d = std::env::temp_dir().join(format!("songjar-test-{}", std::process::id()));
        fs::create_dir_all(&d).unwrap();
        let made: Vec<String> = (0..2).map(|i| {
            let f = d.join("song.mp3");
            fs::write(&f, [i]).unwrap();
            place(&d, "A", "T", &f).unwrap().file_name().unwrap().to_string_lossy().into()
        }).collect();
        assert_eq!(made, ["T.mp3", "T (2).mp3"]);
        assert_eq!(fs::read(d.join("A/T.mp3")).unwrap(), [0]);
        fs::remove_dir_all(d).unwrap();
    }
}
