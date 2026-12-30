//! Fetches the helper programs Songjar needs, so nobody has to install anything.
//! spotDL follows its newest release, because older ones stop working when YouTube changes.
//! yt-dlp finds the audio of a song so it can play without being saved, and follows its newest release too.
//! Deno is a small JavaScript runtime that both need for some YouTube songs.
//! Every download is checked against a SHA-256 checksum before they are ever run.
use crate::net;
use anyhow::{Context, Result, bail};
use serde::Serialize;
use std::{env::consts::{ARCH, OS}, fs, io, path::{Path, PathBuf}, sync::{Condvar, Mutex}, time::{Duration, SystemTime}};

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(tag = "state", rename_all = "lowercase")]
pub enum Phase {
    Working { what: String, done: u64, total: u64 },
    Ready,
    Failed { error: String },
}

#[derive(Clone)]
pub struct Paths { pub spotdl: PathBuf, pub ytdlp: PathBuf, pub ffmpeg: PathBuf, /** the folder Deno is in */ pub bin: PathBuf }

pub struct Tools { dir: PathBuf, phase: Mutex<(Phase, Option<Paths>)>, cv: Condvar }

const FFMPEG: &str = "https://github.com/eugeneware/ffmpeg-static/releases/download/b6.1.1";
fn ffmpeg_asset() -> Option<(&'static str, &'static str)> {
    Some(match (OS, ARCH) {
        ("windows", _) => ("ffmpeg-win32-x64.gz", "8883a3dffbd0a16cf4ef95206ea05283f78908dbfb118f73c83f4951dcc06d77"),
        ("macos", "aarch64") => ("ffmpeg-darwin-arm64.gz", "8923876afa8db5585022d7860ec7e589af192f441c56793971276d450ed3bbfa"),
        ("macos", _) => ("ffmpeg-darwin-x64.gz", "929b375c1182d956c51f7ac25e0b2b0411fb01f6f407aa15c9758efeb4242106"),
        ("linux", "x86_64") => ("ffmpeg-linux-x64.gz", "bfe8a8fc511530457b528c48d77b5737527b504a3797a9bc4866aeca69c2dffa"),
        ("linux", "aarch64") => ("ffmpeg-linux-arm64.gz", "754a678672298bc68156adff58aa7385a592c2b30b1d0ae8750c45c915c4bac0"),
        _ => return None,
    })
}

/// "4.6.0.exe" -> [4, 6, 0]
fn version(name: &str) -> Vec<u32> {
    name.trim_end_matches(".exe").split('.').map_while(|p| p.parse().ok()).collect()
}

/// The newest installed version of a tool. Older ones are deleted.
fn installed(dir: &Path, prefix: &str) -> Option<PathBuf> {
    let mut v: Vec<(Vec<u32>, PathBuf)> = fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path())
        .filter_map(|p| { let n = p.file_name()?.to_str()?.strip_prefix(prefix)?; (!n.ends_with(".part")).then(|| (version(n), p.clone())) }).collect();
    v.sort();
    let new = v.pop()?.1;
    for (_, p) in v { let _ = if p.is_dir() { fs::remove_dir_all(p) } else { fs::remove_file(p) }; }
    Some(new)
}

/// yt-dlp's download for this computer, and the name of the program inside it.
fn ytdlp_asset() -> Result<(&'static str, &'static str)> {
    Ok(match (OS, ARCH) {
        ("windows", _) => ("yt-dlp_win.zip", "yt-dlp.exe"),
        ("macos", _) => ("yt-dlp_macos.zip", "yt-dlp_macos"),
        ("linux", "x86_64") => ("yt-dlp_linux.zip", "yt-dlp_linux"),
        ("linux", "aarch64") => ("yt-dlp_linux_aarch64.zip", "yt-dlp_linux_aarch64"),
        _ => bail!("yt-dlp has no build for this computer"),
    })
}

/// The newest GitHub release of a project: its version, plus the link and checksum of the file ending in `end`.
fn newest(repo: &str, end: &str) -> Result<(String, String, String)> {
    let rel = net::get_json(&format!("https://api.github.com/repos/{repo}/releases/latest")).with_context(|| format!("couldn't reach GitHub to get {repo}"))?;
    let tag = rel["tag_name"].as_str().context("GitHub sent an odd answer")?.trim_start_matches('v').to_string();
    let a = rel["assets"].as_array().into_iter().flatten().find(|a| a["name"].as_str().is_some_and(|n| n.ends_with(end))).with_context(|| format!("the newest {repo} has no build for this system"))?;
    let sum = a["digest"].as_str().and_then(|d| d.strip_prefix("sha256:")).with_context(|| format!("{repo} came without a checksum"))?;
    Ok((tag, a["browser_download_url"].as_str().context("no download link")?.to_string(), sum.to_string()))
}

fn runnable(_p: &Path) -> Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(_p, fs::Permissions::from_mode(0o755))?;
    }
    Ok(())
}

impl Tools {
    pub fn new(dir: PathBuf) -> Self {
        Self { dir, phase: Mutex::new((Phase::Working { what: "Getting ready".into(), done: 0, total: 0 }, None)), cv: Condvar::new() }
    }

    pub fn phase(&self) -> Phase { self.phase.lock().unwrap().0.clone() }

    fn set(&self, p: Phase, paths: Option<Paths>, tell: &impl Fn(&Phase)) {
        tell(&p);
        *self.phase.lock().unwrap() = (p, paths);
        self.cv.notify_all();
    }

    /// Blocks until the tools are there, or until fetching them has failed.
    pub fn wait(&self) -> Result<Paths> {
        let mut g = self.phase.lock().unwrap();
        loop {
            match &*g {
                (Phase::Ready, Some(p)) => return Ok(p.clone()),
                (Phase::Failed { error }, _) => bail!("{error}"),
                _ => g = self.cv.wait(g).unwrap(),
            }
        }
    }

    pub fn setup(&self, tell: impl Fn(&Phase)) {
        self.set(Phase::Working { what: "Getting ready".into(), done: 0, total: 0 }, None, &tell);
        match self.fetch(&tell) {
            Ok(p) => {
                self.set(Phase::Ready, Some(p), &tell);
                // newer versions are picked up in the background, at most once a day
                if self.stale() {
                    let (s, y) = (self.fetch_spotdl(&|_, _| {}), self.fetch_ytdlp(&|_, _| {}));
                    if s.is_ok() && y.is_ok() { let _ = fs::write(self.dir.join("checked"), ""); }
                    if let (_, Some(p)) = &mut *self.phase.lock().unwrap() {
                        if let Ok(s) = s { p.spotdl = s }
                        if let Ok(y) = y { p.ytdlp = y }
                    }
                }
            }
            Err(e) => self.set(Phase::Failed { error: format!("{e:#}") }, None, &tell),
        }
    }

    fn stale(&self) -> bool {
        fs::metadata(self.dir.join("checked")).and_then(|m| m.modified()).ok()
            .and_then(|t| SystemTime::now().duration_since(t).ok()).is_none_or(|d| d > Duration::from_secs(86400))
    }

    fn fetch(&self, tell: &impl Fn(&Phase)) -> Result<Paths> {
        fs::create_dir_all(&self.dir)?;
        let step = |what: &str| {
            let (what, last) = (what.to_string(), std::cell::Cell::new(0));
            move |done: u64, total: u64| if done - last.get() > 500_000 || done == total {
                last.set(done);
                let p = Phase::Working { what: what.clone(), done, total };
                tell(&p);
                self.phase.lock().unwrap().0 = p;
            }
        };
        let spotdl = match installed(&self.dir, "spotdl-") { Some(p) => p, None => self.fetch_spotdl(&step("spotDL"))? };
        let ytdlp = match installed(&self.dir, "yt-dlp-") { Some(p) => p.join(ytdlp_asset()?.1), None => self.fetch_ytdlp(&step("yt-dlp"))? };
        let ffmpeg = self.dir.join(if cfg!(windows) { "ffmpeg.exe" } else { "ffmpeg" });
        if !ffmpeg.exists() {
            let (name, sum) = ffmpeg_asset().context("there is no ffmpeg build for this computer")?;
            let gz = self.dir.join("ffmpeg.gz");
            net::download(&format!("{FFMPEG}/{name}"), &gz, Some(sum), step("ffmpeg"))?;
            let part = self.dir.join("ffmpeg.unpack");
            io::copy(&mut flate2::read::GzDecoder::new(fs::File::open(&gz)?), &mut fs::File::create(&part)?)?;
            runnable(&part)?;
            fs::rename(&part, &ffmpeg)?;
            let _ = fs::remove_file(gz);
        }
        let deno = self.dir.join(if cfg!(windows) { "deno.exe" } else { "deno" });
        if !deno.exists() {
            let target = match (OS, ARCH) {
                ("windows", _) => "x86_64-pc-windows-msvc",
                ("macos", "aarch64") => "aarch64-apple-darwin",
                ("macos", _) => "x86_64-apple-darwin",
                ("linux", "aarch64") => "aarch64-unknown-linux-gnu",
                _ => "x86_64-unknown-linux-gnu",
            };
            let (_, url, sum) = newest("denoland/deno", &format!("deno-{target}.zip"))?;
            let zip = self.dir.join("deno.zip");
            net::download(&url, &zip, Some(&sum), step("Deno"))?;
            let part = self.dir.join("deno.unpack");
            let mut archive = zip::ZipArchive::new(fs::File::open(&zip)?)?;
            io::copy(&mut archive.by_name(if cfg!(windows) { "deno.exe" } else { "deno" })?, &mut fs::File::create(&part)?)?;
            runnable(&part)?;
            fs::rename(&part, &deno)?;
            drop(archive);
            let _ = fs::remove_file(zip);
        }
        Ok(Paths { spotdl, ytdlp, ffmpeg, bin: self.dir.clone() })
    }

    fn fetch_spotdl(&self, progress: &impl Fn(u64, u64)) -> Result<PathBuf> {
        let end = match (OS, ARCH) { ("windows", _) => "-win32.exe", ("macos", _) => "-darwin", ("linux", "x86_64") => "-linux", _ => bail!("spotDL has no build for this computer") };
        let (tag, url, sum) = newest("spotDL/spotify-downloader", end)?;
        if version(&tag).is_empty() { bail!("GitHub sent an odd version number") }
        let dest = self.dir.join(format!("spotdl-{tag}{}", if cfg!(windows) { ".exe" } else { "" }));
        if !dest.exists() {
            net::download(&url, &dest, Some(&sum), |d, t| progress(d, t))?;
            runnable(&dest)?;
        }
        Ok(dest)
    }

    /// Kept unpacked in its own folder, because the single-file version unpacks itself on every start.
    fn fetch_ytdlp(&self, progress: &impl Fn(u64, u64)) -> Result<PathBuf> {
        let (asset, exe) = ytdlp_asset()?;
        let (tag, url, sum) = newest("yt-dlp/yt-dlp", asset)?;
        if version(&tag).is_empty() || !tag.bytes().all(|b| b.is_ascii_digit() || b == b'.') { bail!("GitHub sent an odd version number") }
        let dest = self.dir.join(format!("yt-dlp-{tag}"));
        if !dest.exists() {
            let (zip, part) = (self.dir.join("ytdlp.zip"), self.dir.join(format!("yt-dlp-{tag}.part")));
            net::download(&url, &zip, Some(&sum), |d, t| progress(d, t))?;
            let _ = fs::remove_dir_all(&part);
            zip::ZipArchive::new(fs::File::open(&zip)?)?.extract(&part)?;
            runnable(&part.join(exe))?;
            fs::rename(&part, &dest)?;
            let _ = fs::remove_file(zip);
        }
        Ok(dest.join(exe))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn versions_sort_as_numbers() {
        assert_eq!(version("4.10.2.exe"), [4, 10, 2]);
        assert!(version("4.10.0") > version("4.9.9"));
        assert!(version("../evil").is_empty());
    }
}
