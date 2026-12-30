//! A direct link to an audio file. This is what sources made by mods use.
use super::{Source, is_audio};
use crate::{library::Hit, net, tools::Tools};
use anyhow::{Result, bail};
use std::{path::{Path, PathBuf}, thread, time::{Duration, Instant}};

pub struct Link;
impl Source for Link {
    fn id(&self) -> &'static str { "link" }
    fn name(&self) -> &'static str { "Links from mods" }
    fn about(&self) -> &'static str { "Downloads the links that mods find" }
    fn search(&self, _: &str) -> Result<Vec<Hit>> { Ok(vec![]) }
    fn fetch(&self, hit: &Hit, dir: &Path, _: &Tools) -> Result<PathBuf> { fetch(&hit.key, dir) }
    fn link(&self, hit: &Hit, _: &Tools, _: bool) -> Result<super::Link> { Ok(super::Link { url: hit.key.clone(), from: 0.0 }) }
}

pub fn fetch(url: &str, dir: &Path) -> Result<PathBuf> {
    if !url.starts_with("https://") { bail!("only https links can be downloaded") }
    let file = url.split(['?', '#']).next().unwrap_or(url);
    let ext = Path::new(file).extension().and_then(|e| e.to_str()).unwrap_or("mp3").to_ascii_lowercase();
    let dest = dir.join(format!("song.{ext}"));
    if !is_audio(&dest) { bail!("that link isn't an audio file Songjar can play") }
    // 4 Mbit/s: saving is never urgent
    let start = Instant::now();
    net::download(url, &dest, None, |done, _| thread::sleep(Duration::from_secs_f64(done as f64 / 500_000.0).saturating_sub(start.elapsed())))?;
    Ok(dest)
}
