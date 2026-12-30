//! What you listened to, and the suggestions made from it.
//! The history is a plain text file, one JSON object per line. The file never leaves the computer.
use crate::library::Song;
use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::{collections::HashMap, fs, io::Write, path::PathBuf};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Event {
    /// Unix seconds
    pub t: i64,
    /// Local hour, 0 to 23
    pub hour: u32,
    pub song: i64,
    pub artist: String,
    /// "finish" or "skip"
    pub what: String,
}

pub struct History(pub PathBuf);

impl History {
    pub fn log(&self, e: &Event) -> Result<()> {
        let mut f = fs::OpenOptions::new().create(true).append(true).open(&self.0)?;
        writeln!(f, "{}", serde_json::to_string(e)?)?;
        Ok(())
    }
    /// Lines that can't be read (say, after a hand edit) are left out.
    pub fn read(&self) -> Vec<Event> {
        fs::read_to_string(&self.0).unwrap_or_default().lines().filter_map(|l| serde_json::from_str(l).ok()).collect()
    }
    pub fn clear(&self) -> Result<()> {
        if self.0.exists() { fs::remove_file(&self.0)? }
        Ok(())
    }
}

#[derive(Debug, Serialize)]
pub struct Pick {
    pub song: i64,
    pub why: String,
    pub score: f64,
}

/// `weights` are the three sliders: artist, time of day, not heard lately.
pub fn suggest(songs: &[Song], events: &[Event], weights: [f64; 3], now: i64, hour: u32) -> Vec<Pick> {
    #[derive(Default)]
    struct Stat { finish: f64, skip: f64, near: f64, last: i64 }
    let near = |h: u32| { let d = (h as i32 - hour as i32).abs(); d.min(24 - d) <= 2 };
    let (mut by_song, mut by_artist): (HashMap<i64, Stat>, HashMap<String, Stat>) = Default::default();
    for e in events {
        for s in [by_song.entry(e.song).or_default(), by_artist.entry(e.artist.to_lowercase()).or_default()] {
            if e.what == "skip" { s.skip += 1.0 } else {
                s.finish += 1.0;
                if near(e.hour) { s.near += 1.0 }
            }
            s.last = s.last.max(e.t);
        }
    }
    let liked = |s: &Stat| (s.finish - 0.7 * s.skip).max(0.0);
    let top = by_artist.values().map(liked).fold(1.0, f64::max);
    let none = Stat::default();

    let mut picks: Vec<(Pick, String)> = songs.iter().map(|s| {
        let artist = s.hit.artist.to_lowercase();
        let (a, own) = (by_artist.get(&artist).unwrap_or(&none), by_song.get(&s.id).unwrap_or(&none));
        // +3 keeps one single play at this hour from counting as a habit
        let daily = (0.6 * own.near / (own.finish + 3.0) + 0.4 * a.near / (a.finish + 3.0)) * 1.5;
        let new = own.last == 0;
        let rest = if new { 0.8 } else { ((now - own.last) as f64 / (30.0 * 86400.0)).clamp(0.0, 1.0) };
        let part = [weights[0] * liked(a) / top, weights[1] * daily.min(1.0), weights[2] * rest];
        let best = (0..3).fold(0, |b, i| if part[i] > part[b] { i } else { b });
        let why = match best {
            _ if part[best] <= 0.0 => "Just because".into(),
            0 => if a.finish >= 5.0 { format!("You play {} a lot", s.hit.artist) } else { format!("You’ve been playing {}", s.hit.artist) },
            1 => match hour { 5..=11 => "You play this in the morning", 12..=17 => "You play this in the afternoon", 18..=22 => "You play this in the evening", _ => "You play this at night" }.into(),
            _ if new => "You haven’t played it yet".into(),
            _ => "You haven’t heard it lately".into(),
        };
        // skipping a song pushes it down; finishing it again makes up for that
        let score = part.iter().sum::<f64>() / (1.0 + (own.skip - 0.5 * own.finish).max(0.0));
        (Pick { song: s.id, why, score }, artist)
    }).collect();
    picks.sort_by(|a, b| b.0.score.total_cmp(&a.0.score).then(a.0.song.cmp(&b.0.song)));

    // no more than three by one artist, so one favourite can't fill the page
    let mut seen: HashMap<String, u32> = HashMap::new();
    picks.into_iter().filter(|(_, a)| { let n = seen.entry(a.clone()).or_default(); *n += 1; *n <= 3 }).map(|p| p.0).take(24).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::Hit;
    const DAY: i64 = 86400;
    fn song(id: i64, artist: &str) -> Song { Song { id, hit: Hit { artist: artist.into(), ..Default::default() }, path: None, kept: true, added: 0 } }
    fn ev(song: i64, artist: &str, days_ago: i64, hour: u32, what: &str) -> Event { Event { t: 100 * DAY - days_ago * DAY, hour, song, artist: artist.into(), what: what.into() } }
    fn first(s: &[Song], e: &[Event], w: [f64; 3], hour: u32) -> i64 { suggest(s, e, w, 100 * DAY, hour)[0].song }

    #[test]
    fn each_slider_does_what_it_says() {
        let s = [song(1, "Marla"), song(2, "Tin"), song(3, "Dale")];
        let mut e: Vec<Event> = (0..9).map(|_| ev(1, "Marla", 1, 12, "finish")).collect();
        e.extend((0..4).map(|_| ev(2, "Tin", 1, 23, "finish")));
        e.push(ev(3, "Dale", 60, 12, "finish"));
        assert_eq!(first(&s, &e, [1., 0., 0.], 23), 1);
        assert_eq!(first(&s, &e, [0., 1., 0.], 0), 2, "23h and 0h are close to each other");
        assert_eq!(first(&s, &e, [0., 0., 1.], 23), 3);
    }

    #[test]
    fn skips_push_down_and_artists_are_mixed() {
        let s = [song(1, "A"), song(2, "A")];
        let e = [ev(1, "A", 9, 9, "finish"), ev(2, "A", 9, 9, "finish"), ev(2, "A", 9, 9, "skip"), ev(2, "A", 9, 9, "skip")];
        assert_eq!(first(&s, &e, [7., 4., 3.], 9), 1);
        let many: Vec<Song> = (0..10).map(|i| song(i, "A")).collect();
        assert_eq!(suggest(&many, &[], [7., 4., 3.], 0, 9).len(), 3);
    }

    #[test]
    fn works_with_nothing() {
        assert!(suggest(&[], &[], [7., 4., 3.], 0, 9).is_empty());
        assert_eq!(suggest(&[song(1, "A")], &[], [0.; 3], 0, 9)[0].why, "Just because");
    }
}
