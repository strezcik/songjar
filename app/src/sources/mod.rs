//! Where music comes from. To add a source in Rust, implement `Source` and list it in `all()`.
//! Mods can add sources in JavaScript instead: those give a direct link, which `link` downloads.
mod archive;
mod link;
mod spotdl;
pub mod ytdlp;

use crate::{library::Hit, tools::Tools};
use anyhow::Result;
use std::path::{Path, PathBuf};

/// Anything longer, in seconds, is usually a mix or a loop, so search leaves it out.
pub const LONGEST: u32 = 600;

/// Where a song can be streamed from. YouTube opens some links only a few seconds after giving
/// them out: `from` is that moment, in seconds since 1970.
#[derive(Clone, Debug, PartialEq)]
pub struct Link { pub url: String, pub from: f64 }

pub trait Source: Send + Sync {
    fn id(&self) -> &'static str;
    fn name(&self) -> &'static str;
    fn about(&self) -> &'static str;
    fn search(&self, query: &str) -> Result<Vec<Hit>>;
    /// Puts the audio file somewhere in `dir`, which is empty, and returns its path.
    fn fetch(&self, hit: &Hit, dir: &Path, tools: &Tools) -> Result<PathBuf>;
    /// A direct https link to the audio, for listening without saving.
    /// `early` means nobody has clicked the song yet.
    fn link(&self, hit: &Hit, tools: &Tools, early: bool) -> Result<Link>;
}

pub fn all() -> [&'static dyn Source; 3] { [&spotdl::SpotDl, &archive::Archive, &link::Link] }
pub fn get(id: &str) -> Option<&'static dyn Source> { all().into_iter().find(|s| s.id() == id) }

pub const AUDIO: [&str; 6] = ["mp3", "flac", "ogg", "m4a", "wav", "oga"];
pub fn is_audio(p: &Path) -> bool {
    p.extension().and_then(|e| e.to_str()).is_some_and(|e| AUDIO.contains(&e.to_ascii_lowercase().as_str()))
}
/// Songs similar to this one. Only YouTube Music knows that, so a song from elsewhere is looked up there first.
pub fn similar(hit: &Hit) -> Result<Vec<Hit>> { spotdl::similar(hit) }
/// "3:05" -> 185
fn clock(s: &str) -> Option<u32> {
    let v: Vec<u32> = s.trim().split(':').map(|p| p.parse().ok()).collect::<Option<_>>()?;
    (v.len() > 1).then(|| v.iter().fold(0, |a, b| a * 60 + b))
}
