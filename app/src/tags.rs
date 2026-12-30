//! Reading and writing the title, artist and cover inside audio files.
use crate::library::Hit;
use anyhow::Result;
use lofty::{config::WriteOptions, file::{AudioFile, TaggedFileExt}, picture::{Picture, PictureType}, tag::{Accessor, Tag, TagExt}};
use std::path::Path;

pub fn read(path: &Path) -> Hit {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy().to_string();
    let mut h = Hit { source: "file".into(), key: path.to_string_lossy().into(), title: stem, ..Default::default() };
    let Ok(f) = lofty::read_from_path(path) else { return h };
    h.secs = f.properties().duration().as_secs() as u32;
    if let Some(t) = f.primary_tag().or(f.first_tag()) {
        if let Some(x) = t.title().filter(|x| !x.trim().is_empty()) { h.title = x.to_string() }
        h.artist = t.artist().map(|x| x.to_string()).unwrap_or_default();
        h.album = t.album().map(|x| x.to_string()).unwrap_or_default();
    }
    h
}

pub fn cover(path: &Path) -> Option<Vec<u8>> {
    let f = lofty::read_from_path(path).ok()?;
    f.tags().iter().flat_map(|t| t.pictures()).next().map(|p| p.data().to_vec())
}

/// Writes what Songjar knows, and adds `art` if the file has no picture. Returns the length in seconds.
pub fn write(path: &Path, h: &Hit, art: Option<Vec<u8>>) -> Result<u32> {
    let f = lofty::read_from_path(path)?;
    let mut t = f.primary_tag().cloned().unwrap_or_else(|| Tag::new(f.primary_tag_type()));
    t.set_title(h.title.clone());
    if !h.artist.is_empty() { t.set_artist(h.artist.clone()) }
    if !h.album.is_empty() { t.set_album(h.album.clone()) }
    if let Some(art) = art.filter(|_| t.pictures().is_empty()) {
        if let Ok(mut p) = Picture::from_reader(&mut art.as_slice()) { p.set_pic_type(PictureType::CoverFront); t.push_picture(p) }
    }
    t.save_to_path(path, WriteOptions::default())?;
    Ok(f.properties().duration().as_secs() as u32)
}

#[cfg(test)]
mod tests {
    use super::*;
    /// One second of silence as an MP3: enough valid frames for a reader to accept the file.
    fn mp3() -> Vec<u8> {
        let mut frame = vec![0u8; 417];
        frame[..4].copy_from_slice(&[0xFF, 0xFB, 0x90, 0x00]);
        frame.repeat(39)
    }
    #[test]
    fn writes_tags_and_a_cover_into_an_mp3() {
        let p = std::env::temp_dir().join(format!("songjar-tags-{}.mp3", std::process::id()));
        std::fs::write(&p, mp3()).unwrap();
        let h = Hit { title: "Títle".into(), artist: "Ann".into(), album: "LP".into(), ..Default::default() };
        let art = include_bytes!("../icons/32x32.png").to_vec();
        write(&p, &h, Some(art.clone())).unwrap();
        let got = read(&p);
        assert_eq!((got.title.as_str(), got.artist.as_str(), got.album.as_str()), ("Títle", "Ann", "LP"));
        assert_eq!(cover(&p), Some(art));
        std::fs::remove_file(p).unwrap();
    }
}
