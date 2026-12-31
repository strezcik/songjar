//! Copies a Spotify playlist: reads the names of its songs and finds each one on YouTube Music.
//! The names come from the small player page that Spotify makes for other websites. It needs no login,
//! but shows no more than the first 100 songs. A CSV file, as made by Exportify, has no such limit.
use crate::{discover::{ident, same_artist}, library::Hit, net, sources};
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{fs, path::Path};

/// A song as Spotify describes it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Wish { pub title: String, pub artist: String, pub secs: u32 }
#[derive(Debug, Serialize)]
pub struct List { pub name: String, pub songs: Vec<Wish>, /** there may be more than Spotify shows */ pub cut: bool }
const SHOWN: usize = 100;

pub fn read(from: &str) -> Result<List> {
    let (kind, id) = parse(from).context("That isn’t a link to a Spotify playlist or album")?;
    let mut res = net::agent().get(format!("https://open.spotify.com/embed/{kind}/{id}")).call().context("Couldn’t reach Spotify")?;
    page(&res.body_mut().read_to_string()?)
}

/// "https://open.spotify.com/intl-de/playlist/abc?si=1" or "spotify:playlist:abc" -> ("playlist", "abc")
fn parse(link: &str) -> Option<(&str, &str)> {
    let link = link.trim();
    let rest = match link.strip_prefix("spotify:") {
        Some(r) => r,
        None => link.trim_start_matches("https://").trim_start_matches("http://").strip_prefix("open.spotify.com/")?,
    };
    let mut parts = rest.split(['/', ':', '?', '#']).skip_while(|p| p.starts_with("intl-") || *p == "embed");
    let kind = parts.next().filter(|k| ["playlist", "album"].contains(k))?;
    parts.next().filter(|id| id.len() == 22 && id.bytes().all(|b| b.is_ascii_alphanumeric())).map(|id| (kind, id))
}

fn page(html: &str) -> Result<List> {
    let private = "Spotify doesn’t show this one. Is the playlist private? Make it public for a moment, or use a CSV file";
    let data = html.split_once("id=\"__NEXT_DATA__\"").and_then(|x| x.1.split_once('>')).and_then(|x| x.1.split_once("</script>")).context(private)?.0;
    let v: Value = serde_json::from_str(data).context(private)?;
    let e = &v["props"]["pageProps"]["state"]["data"]["entity"];
    let text = |v: &Value| v.as_str().unwrap_or_default().replace('\u{a0}', " ").trim().to_string();
    let songs: Vec<_> = e["trackList"].as_array().context(private)?.iter()
        .map(|t| Wish { title: text(&t["title"]), artist: text(&t["subtitle"]), secs: (t["duration"].as_f64().unwrap_or(0.0) / 1000.0).round() as u32 })
        .filter(|w| !w.title.is_empty()).collect();
    if songs.is_empty() { bail!("There are no songs in it") }
    Ok(List { name: text(&e["name"]), cut: songs.len() >= SHOWN, songs })
}

pub fn read_file(path: &Path) -> Result<List> {
    if fs::metadata(path)?.len() > 20 << 20 { bail!("That file is too big to be a playlist") }
    let name = path.file_stem().unwrap_or_default().to_string_lossy().replace('_', " ");
    Ok(List { name, songs: table(&String::from_utf8_lossy(&fs::read(path)?))?, cut: false })
}

fn table(text: &str) -> Result<Vec<Wish>> {
    let rows = csv(text.trim_start_matches('\u{feff}'));
    let head: Vec<String> = rows.first().context("That file is empty")?.iter().map(|h| h.trim().to_lowercase()).collect();
    let col = |names: &[&str]| names.iter().find_map(|n| head.iter().position(|h| h == n));
    let title = col(&["track name", "title", "name", "track", "song"]).context("That file has no column with song names")?;
    let artist = col(&["artist name(s)", "artist name", "artists", "artist"]).context("That file has no column with artists")?;
    let ms = col(&["track duration (ms)", "duration (ms)", "duration_ms"]);
    let songs: Vec<_> = rows[1..].iter().filter_map(|r| {
        let get = |i: usize| r.get(i).map(|s| s.trim().to_string()).unwrap_or_default();
        // Exportify puts a semicolon between artists
        Some(Wish { title: Some(get(title)).filter(|t| !t.is_empty())?, artist: get(artist).replace(';', ", "), secs: ms.and_then(|m| get(m).parse::<f64>().ok()).map_or(0, |m| (m / 1000.0).round() as u32) })
    }).collect();
    if songs.is_empty() { bail!("There are no songs in that file") }
    Ok(songs)
}
/// Commas may be inside quotes, and a quote inside quotes is written twice.
fn csv(text: &str) -> Vec<Vec<String>> {
    let (mut rows, mut row, mut cell, mut quoted, mut it) = (vec![], vec![], String::new(), false, text.chars().peekable());
    while let Some(c) = it.next() {
        match c {
            '"' if quoted && it.peek() == Some(&'"') => { it.next(); cell.push('"') }
            '"' if quoted || cell.is_empty() => quoted = !quoted,
            ',' if !quoted => row.push(std::mem::take(&mut cell)),
            '\r' if !quoted => {}
            '\n' if !quoted => { row.push(std::mem::take(&mut cell)); rows.push(std::mem::take(&mut row)) }
            _ => cell.push(c),
        }
    }
    if !cell.is_empty() || !row.is_empty() { row.push(cell); rows.push(row) }
    rows.retain(|r| r.iter().any(|c| !c.trim().is_empty()));
    rows
}

/// The same song on YouTube Music, or nothing if no result is close enough.
pub fn find(w: &Wish) -> Result<Option<Hit>> {
    let yt = sources::get("spotdl").context("YouTube Music isn’t available")?;
    Ok(best(w, yt.search(&format!("{} {}", w.artist, w.title))?))
}

fn best(w: &Wish, hits: Vec<Hit>) -> Option<Hit> {
    let mut top = None::<(i32, Hit)>;
    for h in hits { if let Some(p) = points(w, &h) && top.as_ref().is_none_or(|t| p > t.0) { top = Some((p, h)) } }
    top.map(|t| t.1)
}
/// How well a result fits. Another artist, another title or a very different length is no fit at all.
fn points(w: &Wish, h: &Hit) -> Option<i32> {
    const KINDS: [&str; 16] = ["live", "remix", "karaoke", "cover", "instrumental", "acoustic", "sped", "slowed", "nightcore", "tribute", "demo", "8d", "outtake", "alternate", "unreleased", "rehearsal"];
    let words = |s: &str| s.to_lowercase().split(|c: char| !c.is_alphanumeric()).map(String::from).collect::<Vec<_>>();
    let lower = |s: &str| s.to_lowercase();
    let artist = if same_artist(&w.artist, &h.artist) { 3 }
        // the artists may be in another order
        else if w.artist.split([',', '&']).map(str::trim).any(|a| a.chars().count() > 2 && lower(&h.artist).contains(&lower(a))) { 2 }
        else { return None };
    let title = if ident(&w.title, "") == ident(&h.title, "") { 4 } else {
        let (a, b) = (words(&w.title).join(" "), words(&h.title).join(" "));
        if a.trim().chars().count() > 3 && b.trim().chars().count() > 3 && (a.contains(b.trim()) || b.contains(a.trim())) { 2 } else { return None }
    };
    let length = if w.secs == 0 || h.secs == 0 { 0 } else { match w.secs.abs_diff(h.secs) { 0..=3 => 4, 4..=10 => 2, 11..=30 => 0, 31..=90 => -3, _ => return None } };
    let (a, b) = (words(&w.title), words(&h.title));
    let other = KINDS.iter().filter(|k| a.iter().any(|x| x == *k) != b.iter().any(|x| x == *k)).count() as i32;
    Some(artist + title + length - 4 * other).filter(|p| *p > 2)
}

#[cfg(test)]
mod tests {
    use super::*;
    const ID: &str = "0123456789abcdefghijAB";
    fn hit(key: &str, title: &str, artist: &str, secs: u32) -> Hit { Hit { key: key.into(), title: title.into(), artist: artist.into(), secs, ..Default::default() } }
    fn wish(title: &str, artist: &str, secs: u32) -> Wish { Wish { title: title.into(), artist: artist.into(), secs } }

    #[test]
    fn reads_links() {
        for l in [format!("https://open.spotify.com/playlist/{ID}?si=x"), format!(" open.spotify.com/intl-de/playlist/{ID}"), format!("spotify:playlist:{ID}")] { assert_eq!(parse(&l), Some(("playlist", ID)), "{l}") }
        assert_eq!(parse(&format!("https://open.spotify.com/album/{ID}")), Some(("album", ID)));
        for l in [format!("https://open.spotify.com/track/{ID}"), format!("https://evil.example/playlist/{ID}"), "https://open.spotify.com/playlist/../../x".into(), String::new()] { assert_eq!(parse(&l), None, "{l}") }
    }
    #[test]
    fn reads_the_page() {
        let html = r#"<script id="__NEXT_DATA__" type="application/json">{"props":{"pageProps":{"state":{"data":{"entity":{"name":"Mix","trackList":[{"title":"A","subtitle":"Ann,\u00a0Bo","duration":225834}]}}}}}}</script>"#;
        let l = page(html).unwrap();
        assert_eq!((l.name.as_str(), l.cut, &l.songs[..]), ("Mix", false, &[wish("A", "Ann, Bo", 226)][..]));
        assert!(page(r#"<script id="__NEXT_DATA__">{"props":{"pageProps":{"status":404}}}</script>"#).is_err());
    }
    #[test]
    fn reads_a_file() {
        let t = "\u{feff}\"Track URI\",\"Track Name\",\"Album Name\",\"Artist Name(s)\",\"Track Duration (ms)\"\r\nx,\"Say \"\"Hi\"\", you\",LP,\"Ann;Bo\",61000\r\n\r\ny,B,LP,Cy,\n";
        assert_eq!(table(t).unwrap(), [wish("Say \"Hi\", you", "Ann, Bo", 61), wish("B", "Cy", 0)]);
        assert!(table("a,b\n1,2").is_err());
    }
    #[test]
    fn picks_the_right_version() {
        let hits = || vec![hit("live", "Dreams (Live)", "Fleetwood Mac", 258), hit("cover", "Dreams", "Someone Else", 257), hit("right", "Dreams (2004 Remaster)", "Fleetwood Mac", 258), hit("long", "Dreams", "Fleetwood Mac", 400)];
        assert_eq!(best(&wish("Dreams - 2004 Remaster", "Fleetwood Mac", 257), hits()).unwrap().key, "right");
        assert_eq!(best(&wish("Dreams - Live", "Fleetwood Mac", 258), hits()).unwrap().key, "live");
        assert_eq!(best(&wish("Get It On", "T. Rex", 264), vec![hit("out", "Get It On [Outtake]", "T. Rex", 265), hit("ok", "Get It On", "T. Rex", 270)]).unwrap().key, "ok");
        assert!(best(&wish("Dreams", "The Cranberries", 270), hits()).is_none());
        assert_eq!(best(&wish("Stay", "Bo, Ann", 100), vec![hit("k", "STAY", "Ann & Bo", 101)]).unwrap().key, "k");
    }
}
