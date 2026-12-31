//! Songs from YouTube Music, saved by spotDL.
//! Songjar searches by itself and gives spotDL the link of the exact recording. Handing spotDL
//! plain words instead makes it guess, and it can come back with a different song.
use super::{Link, Source, clock, is_audio, ytdlp};
use crate::{discover::same_artist, library::Hit, net, tools::{Paths, Tools}};
use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use std::{env, fs, path::{Path, PathBuf}, process::{Child, Command, Stdio}, thread, time::{Duration, Instant}};

pub struct SpotDl;
const LIMIT: Duration = Duration::from_secs(300);
/// Asks YouTube Music for songs only, without videos, albums or artists.
const SONGS: &str = "EgWKAQIIAWoKEAkQBRAKEAMQBA==";

impl Source for SpotDl {
    fn id(&self) -> &'static str { "spotdl" }
    fn name(&self) -> &'static str { "spotDL" }
    fn about(&self) -> &'static str { "Finds songs on YouTube Music and saves them with spotDL" }

    fn search(&self, query: &str) -> Result<Vec<Hit>> {
        let v = ask("search", json!({"query": query, "params": SONGS}))?;
        let mut rows = vec![];
        walk(&v, "musicResponsiveListItemRenderer", &mut rows);
        Ok(rows.into_iter().filter_map(row).collect())
    }

    fn fetch(&self, hit: &Hit, dir: &Path, tools: &Tools) -> Result<PathBuf> {
        check(&hit.key)?;
        let t = tools.wait()?;
        // With everything already filled in, spotDL skips looking the song up, which takes it half a minute
        let url = format!("https://music.youtube.com/watch?v={}", hit.key);
        let info = json!([{"name": hit.title, "artists": [hit.artist], "artist": hit.artist, "genres": [], "disc_number": 1, "disc_count": 1,
            "album_name": hit.album, "album_artist": hit.artist, "duration": hit.secs, "year": 0, "date": "", "track_number": 1, "tracks_count": 1,
            "song_id": hit.key, "explicit": false, "publisher": "", "url": url, "isrc": null, "cover_url": null, "copyright_text": null,
            "download_url": url, "album_id": ""}]);
        fs::write(dir.join("song.spotdl"), info.to_string())?;
        // m4a is what YouTube has, so it's saved untouched. YouTube sometimes says no for a moment, so
        // that gets a second try. A few songs only work as mp3
        let mut last = String::new();
        let m4a = &["--format", "m4a", "--bitrate", "disable"][..];
        for (i, format) in [m4a, m4a, &["--format", "mp3"]].into_iter().enumerate() {
            if i > 0 { thread::sleep(Duration::from_secs(4)) }
            last = run(&t, dir, format)?;
            // spotDL reports success even when it failed, so only the file counts
            let made = fs::read_dir(dir)?.flatten().map(|e| e.path()).find(|p| is_audio(p) && p.metadata().is_ok_and(|m| m.len() > 10_000));
            if let Some(p) = made { return Ok(p) }
        }
        bail!(reason(&last))
    }

    fn link(&self, hit: &Hit, tools: &Tools, early: bool) -> Result<Link> {
        check(&hit.key)?;
        ytdlp::link(&tools.wait()?, &hit.key, early)
    }
}

fn ask(what: &str, mut body: Value) -> Result<Value> {
    body["context"] = json!({"client": {"clientName": "WEB_REMIX", "clientVersion": "1.20260101.01.00", "hl": "en"}});
    let sent = net::agent().post(format!("https://music.youtube.com/youtubei/v1/{what}?prettyPrint=false"))
        .header("origin", "https://music.youtube.com").send_json(body);
    // it says this after too many questions. Asking on would only make it last longer
    if let Err(ureq::Error::StatusCode(403 | 429)) = sent { bail!("YouTube Music is refusing requests from your connection for now. Try again later") }
    Ok(sent.context("couldn't reach YouTube Music")?.body_mut().read_json()?)
}

/// The "radio" YouTube Music makes for a song.
pub fn similar(hit: &Hit) -> Result<Vec<Hit>> {
    let key = if hit.source == "spotdl" { hit.key.clone() } else {
        let found = SpotDl.search(&format!("{} {}", hit.artist, hit.title))?;
        match found.into_iter().take(5).find(|h| same_artist(&h.artist, &hit.artist)) { Some(h) => h.key, None => return Ok(vec![]) }
    };
    check(&key)?;
    let v = ask("next", json!({"videoId": key, "playlistId": format!("RDAMVM{key}"), "isAudioOnly": true}))?;
    let mut rows = vec![];
    walk(&v, "playlistPanelVideoRenderer", &mut rows);
    Ok(rows.into_iter().filter_map(panel).filter(|h| h.key != key).collect())
}

fn check(key: &str) -> Result<()> {
    if key.len() != 11 || !key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') { bail!("that isn't a YouTube song") }
    Ok(())
}
/// Keeps a console window from popping up on Windows.
pub fn quiet(_cmd: &mut Command) {
    #[cfg(windows)]
    { use std::os::windows::process::CommandExt; _cmd.creation_flags(0x0800_0000); }
}
/// Waits for a program to finish, and ends it if it takes longer than `limit`.
fn wait(child: &mut Child, limit: Duration) -> Result<()> {
    let start = Instant::now();
    while child.try_wait()?.is_none() {
        if start.elapsed() > limit {
            let _ = child.kill();
            let _ = child.wait();
            bail!("it didn't finish in time");
        }
        thread::sleep(Duration::from_millis(50));
    }
    Ok(())
}

/// Runs spotDL once and returns what it printed.
fn run(t: &Paths, dir: &Path, format: &[&str]) -> Result<String> {
    let log = dir.join("log.txt");
    let out = fs::File::create(&log)?;
    let path = env::join_paths(std::iter::once(t.bin.clone()).chain(env::split_paths(&env::var_os("PATH").unwrap_or_default())))?;
    let mut cmd = Command::new(&t.spotdl);
    cmd.args(["download", "song.spotdl", "--ffmpeg"]).arg(&t.ffmpeg)
        // 4 Mbit/s: saving is never urgent
        .args(["--yt-dlp-args", "--limit-rate 500K"])
        .args(["--simple-tui", "--lyrics", "--output", "song.{output-ext}"]).args(format)
        // its config and temp files go in here too, instead of the user's home folder
        .env("PATH", path).env("HOME", dir).env("USERPROFILE", dir).env("PYTHONIOENCODING", "utf-8")
        .current_dir(dir).stdin(Stdio::null()).stderr(out.try_clone()?).stdout(out);
    quiet(&mut cmd);
    let mut child = cmd.spawn().context("couldn't start spotDL")?;
    wait(&mut child, LIMIT).context("spotDL took too long")?;
    Ok(fs::read_to_string(&log).unwrap_or_default())
}

fn reason(log: &str) -> String {
    let line = log.lines().map(str::trim).rfind(|l| l.contains("Error")).unwrap_or("it gave no reason");
    format!("spotDL couldn't save it: {}", line.chars().take(200).collect::<String>())
}

fn walk<'a>(v: &'a Value, name: &str, out: &mut Vec<&'a Value>) {
    match v {
        Value::Object(o) => for (k, v) in o { if k == name { out.push(v) } else { walk(v, name, out) } },
        Value::Array(a) => a.iter().for_each(|v| walk(v, name, out)),
        _ => {}
    }
}

fn runs(v: &Value) -> String { v["runs"].as_array().into_iter().flatten().filter_map(|x| x["text"].as_str()).collect() }

fn panel(r: &Value) -> Option<Hit> {
    // only proper recordings: videos often talk before the music, and uploads by fans can be anything
    let kind = &r["navigationEndpoint"]["watchEndpoint"]["watchEndpointMusicSupportedConfigs"]["watchEndpointMusicConfig"]["musicVideoType"];
    if kind.as_str().is_some_and(|k| k != "MUSIC_VIDEO_TYPE_ATV") { return None }
    let about = runs(&r["longBylineText"]);
    let mut parts = about.split(" • ");
    let thumb = r["thumbnail"]["thumbnails"].as_array().and_then(|t| t.last()).and_then(|t| t["url"].as_str()).unwrap_or_default();
    Some(Hit {
        source: "spotdl".into(),
        key: r["videoId"].as_str()?.into(),
        title: Some(runs(&r["title"])).filter(|t| !t.is_empty())?,
        artist: parts.next().unwrap_or_default().into(),
        album: parts.next().unwrap_or_default().into(),
        secs: clock(&runs(&r["lengthText"])).unwrap_or(0),
        cover: thumb.replace("w544-h544", "w400-h400"),
    })
}

fn row(r: &Value) -> Option<Hit> {
    let col = |i: usize| -> String {
        r["flexColumns"][i]["musicResponsiveListItemFlexColumnRenderer"]["text"]["runs"].as_array().into_iter().flatten().filter_map(|x| x["text"].as_str()).collect()
    };
    let about = col(1);
    let mut parts: Vec<&str> = about.split(" • ").collect();
    let secs = parts.last().and_then(|p| clock(p));
    if secs.is_some() { parts.pop(); }
    let thumb = r["thumbnail"]["musicThumbnailRenderer"]["thumbnail"]["thumbnails"].as_array().and_then(|t| t.last()).and_then(|t| t["url"].as_str()).unwrap_or_default();
    Some(Hit {
        source: "spotdl".into(),
        key: r["playlistItemData"]["videoId"].as_str()?.into(),
        title: Some(col(0)).filter(|t| !t.is_empty())?,
        artist: parts.first().copied().unwrap_or_default().into(),
        album: parts.get(1).copied().unwrap_or_default().into(),
        secs: secs.unwrap_or(0),
        cover: thumb.replace("w120-h120", "w400-h400"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reads_a_search_row() {
        let col = |t: &[&str]| json!({"musicResponsiveListItemFlexColumnRenderer": {"text": {"runs": t.iter().map(|t| json!({"text": t})).collect::<Vec<_>>()}}});
        let v = json!({"a": [{"musicResponsiveListItemRenderer": {"playlistItemData": {"videoId": "8dMKK5k4zPA"},
            "flexColumns": [col(&["Night"]), col(&["Ann", " & ", "Bo", " • ", "LP", " • ", "3:03"])],
            "thumbnail": {"musicThumbnailRenderer": {"thumbnail": {"thumbnails": [{"url": "https://x/a=w120-h120-l90"}]}}}}},
            {"musicResponsiveListItemRenderer": {"flexColumns": []}}]});
        let mut rows = vec![];
        walk(&v, "musicResponsiveListItemRenderer", &mut rows);
        let h: Vec<Hit> = rows.into_iter().filter_map(row).collect();
        assert_eq!(h.len(), 1);
        assert_eq!((h[0].title.as_str(), h[0].artist.as_str(), h[0].album.as_str(), h[0].secs), ("Night", "Ann & Bo", "LP", 183));
        assert!(h[0].cover.contains("w400"));
    }
    #[test]
    fn reads_a_similar_song() {
        let t = |t: &[&str]| json!({"runs": t.iter().map(|t| json!({"text": t})).collect::<Vec<_>>()});
        let p = |kind: &str| json!({"videoId": "8dMKK5k4zPA", "title": t(&["Night"]), "longBylineText": t(&["Ann", " & ", "Bo", " • ", "LP", " • ", "2004"]), "lengthText": t(&["3:03"]),
            "thumbnail": {"thumbnails": [{"url": "https://x/a=w60"}, {"url": "https://x/a=w544-h544-l90"}]},
            "navigationEndpoint": {"watchEndpoint": {"watchEndpointMusicSupportedConfigs": {"watchEndpointMusicConfig": {"musicVideoType": kind}}}}});
        let h = panel(&p("MUSIC_VIDEO_TYPE_ATV")).unwrap();
        assert_eq!((h.title.as_str(), h.artist.as_str(), h.album.as_str(), h.secs, h.cover.as_str()), ("Night", "Ann & Bo", "LP", 183, "https://x/a=w400-h400-l90"));
        assert!(panel(&p("MUSIC_VIDEO_TYPE_UGC")).is_none());
    }
    #[test]
    fn explains_failures() { assert!(reason("a\nLookupError: No results\n").contains("No results")); }
}
