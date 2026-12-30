//! The Internet Archive's netlabel collection: free to download, no helper programs needed.
use super::{LONGEST, Source, clock, link};
use crate::{library::Hit, net, tools::Tools};
use anyhow::Result;
use serde_json::Value;
use std::{path::{Path, PathBuf}, thread};

pub struct Archive;

fn enc(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~/".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}
fn at(key: &str) -> String { format!("https://archive.org/download/{}", enc(key)) }
/// Metadata fields are sometimes a string and sometimes a list of them.
fn text(v: &Value) -> String { v.as_str().or_else(|| v[0].as_str()).unwrap_or_default().trim().to_string() }

impl Source for Archive {
    fn id(&self) -> &'static str { "archive" }
    fn name(&self) -> &'static str { "Internet Archive" }
    fn about(&self) -> &'static str { "Free releases from small net labels" }

    fn search(&self, query: &str) -> Result<Vec<Hit>> {
        let words: Vec<String> = query.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_lowercase).collect();
        if words.is_empty() { return Ok(vec![]) }
        let q = enc(&format!("({}) AND collection:netlabels AND mediatype:audio", words.join(" AND ")));
        let found = net::get_json(&format!("https://archive.org/advancedsearch.php?q={q}&fl%5B%5D=identifier&rows=5&sort%5B%5D=downloads+desc&output=json"))?;
        let ids: Vec<String> = found["response"]["docs"].as_array().into_iter().flatten().filter_map(|d| d["identifier"].as_str().map(String::from)).collect();
        let lists: Vec<Vec<Hit>> = thread::scope(|s| {
            let t: Vec<_> = ids.iter().map(|id| s.spawn(move || net::get_json(&format!("https://archive.org/metadata/{}", enc(id))).map(|v| tracks(id, &v)).unwrap_or_default())).collect();
            t.into_iter().map(|t| t.join().unwrap_or_default()).collect()
        });
        let mut hits: Vec<Hit> = lists.concat();
        hits.sort_by_key(|h| { let t = format!("{} {}", h.title, h.artist).to_lowercase(); std::cmp::Reverse(words.iter().filter(|w| t.contains(w.as_str())).count()) });
        hits.retain(|h| h.secs <= LONGEST);
        hits.truncate(15);
        Ok(hits)
    }

    fn fetch(&self, hit: &Hit, dir: &Path, _: &Tools) -> Result<PathBuf> {
        link::fetch(&at(&hit.key), dir)
    }

    fn link(&self, hit: &Hit, _: &Tools, _: bool) -> Result<super::Link> { Ok(super::Link { url: at(&hit.key), from: 0.0 }) }
}

fn tracks(id: &str, v: &Value) -> Vec<Hit> {
    let (album, artist) = (text(&v["metadata"]["title"]), text(&v["metadata"]["creator"]));
    v["files"].as_array().into_iter().flatten().filter_map(|f| {
        let name = f["name"].as_str()?;
        // skip the small previews that sit next to the full file
        if !name.ends_with(".mp3") || f["format"].as_str().is_some_and(|x| x.contains("64Kbps")) { return None }
        let len = f["length"].as_str().unwrap_or_default();
        let or = |a: String, b: &str| if a.is_empty() { b.to_string() } else { a };
        Some(Hit {
            source: "archive".into(),
            key: format!("{id}/{name}"),
            title: or(text(&f["title"]), name.trim_end_matches(".mp3")),
            artist: or(or(text(&f["artist"]), &text(&f["creator"])), &artist),
            album: or(text(&f["album"]), &album),
            secs: clock(len).or_else(|| len.parse::<f64>().ok().map(|s| s as u32)).unwrap_or(0),
            cover: format!("https://archive.org/services/img/{}", enc(id)),
        })
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reads_tracks() {
        let v = serde_json::json!({"metadata": {"title": "LP", "creator": ["Ann", "Bo"]}, "files": [
            {"name": "01 a.mp3", "format": "VBR MP3", "title": "A", "length": "61.4"},
            {"name": "01 a_64kb.mp3", "format": "64Kbps MP3"}, {"name": "c.mp3", "length": "02:05"}, {"name": "x.txt"}]});
        let t = tracks("lp", &v);
        assert_eq!(t.len(), 2);
        assert_eq!((t[0].title.as_str(), t[0].artist.as_str(), t[0].secs, t[0].key.as_str()), ("A", "Ann", 61, "lp/01 a.mp3"));
        assert_eq!((t[1].title.as_str(), t[1].secs), ("c", 125));
        assert_eq!(enc("a b/ü"), "a%20b/%C3%BC");
    }
}
