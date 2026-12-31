//! New songs you haven't come across yet. YouTube Music says what is similar to a song; which songs
//! to ask about, and which answers to show, is worked out here from your own listening.
use crate::{history::Event, library::{Hit, Song}};
use serde::Serialize;
use std::collections::{HashMap, HashSet};

#[derive(Clone, Debug, Serialize)]
pub struct Find { #[serde(flatten)] pub hit: Hit, pub why: String }

/// The same for "Song", "Song (Live)" and "Song - Remastered", so another version isn't sold as new.
pub fn ident(title: &str, artist: &str) -> String {
    let plain = |s: &str| s.chars().filter(|c| c.is_alphanumeric()).collect::<String>();
    let (t, a) = (title.to_lowercase(), artist.to_lowercase());
    let short = plain(t.split(['(', '[']).next().unwrap_or("").split(" - ").next().unwrap_or(""));
    format!("{}|{}", if short.is_empty() { plain(&t) } else { short }, plain(first(&a)))
}
/// "Ann, Bo & Cy" -> "Ann"
fn first(artist: &str) -> &str { artist.split([',', '&']).next().unwrap_or(artist).trim() }
pub fn same_artist(a: &str, b: &str) -> bool { !first(a).is_empty() && first(a).to_lowercase() == first(b).to_lowercase() }

/// Songs you already know, by key and by name.
pub struct Known(HashSet<String>);
impl Known {
    pub fn new<'a>(hits: impl Iterator<Item = &'a Hit>) -> Self { Self(hits.flat_map(|h| [format!("{}:{}", h.source, h.key), ident(&h.title, &h.artist)]).collect()) }
    fn has(&self, h: &Hit) -> bool { self.0.contains(&format!("{}:{}", h.source, h.key)) || self.0.contains(&ident(&h.title, &h.artist)) }
}

/// The songs that say most about your taste, best first: finished often and lately, seldom skipped.
/// The newest songs you added fill it up.
pub fn seeds(songs: &[Song], events: &[Event], now: i64) -> Vec<i64> {
    let mut score: HashMap<i64, f64> = HashMap::new();
    for e in events {
        let age = (now - e.t).max(0) as f64 / 86400.0;
        *score.entry(e.song).or_default() += if e.what == "skip" { -0.7 } else { 0.5f64.powf(age / 30.0) };
    }
    let artist: HashMap<i64, &str> = songs.iter().map(|s| (s.id, first(&s.hit.artist))).collect();
    let mut liked: Vec<_> = score.iter().filter(|(id, s)| **s > 0.0 && artist.contains_key(id)).map(|(id, s)| (*id, *s)).collect();
    liked.sort_by(|a, b| b.1.total_cmp(&a.1).then(b.0.cmp(&a.0)));
    let mut added: Vec<&Song> = songs.iter().filter(|s| s.kept && !score.contains_key(&s.id)).collect();
    added.sort_by_key(|s| std::cmp::Reverse((s.added, s.id)));
    let mut seen: HashMap<String, u32> = HashMap::new();
    liked.into_iter().map(|l| l.0).chain(added.into_iter().map(|s| s.id))
        .filter(|id| { let n = seen.entry(artist[id].to_lowercase()).or_default(); *n += 1; *n <= 2 }).take(20).collect()
}

/// Puts the lists of similar songs together. What several lists agree on comes first; artists you
/// keep skipping are left out, and nobody gets more than two places.
pub fn mix(lists: &[(Hit, Vec<Hit>)], known: &Known, events: &[Event], most: usize) -> Vec<Find> {
    let mut mood: HashMap<String, f64> = HashMap::new();
    for e in events { *mood.entry(first(&e.artist).to_lowercase()).or_default() += if e.what == "skip" { -1.0 } else { 1.0 } }
    let mut all: HashMap<String, (f64, Find)> = HashMap::new();
    for (n, (seed, hits)) in lists.iter().enumerate() {
        for (i, h) in hits.iter().enumerate() {
            if h.secs > crate::sources::LONGEST || known.has(h) || ident(&h.title, &h.artist) == ident(&seed.title, &seed.artist) { continue }
            if mood.get(&first(&h.artist).to_lowercase()).is_some_and(|m| *m <= -2.0) { continue }
            let points = 1.0 / (i as f64 + 6.0) / (1.0 + 0.1 * n as f64);
            all.entry(ident(&h.title, &h.artist)).or_insert_with(|| (0.0, Find { hit: h.clone(), why: format!("{} · like {}", h.artist, seed.title) })).0 += points;
        }
    }
    let mut all: Vec<_> = all.into_values().collect();
    all.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.hit.key.cmp(&b.1.hit.key)));
    let mut seen: HashMap<String, u32> = HashMap::new();
    all.into_iter().map(|a| a.1).filter(|f| { let n = seen.entry(first(&f.hit.artist).to_lowercase()).or_default(); *n += 1; *n <= 2 }).take(most).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn hit(k: &str, artist: &str) -> Hit { Hit { source: "t".into(), key: k.into(), title: k.into(), artist: artist.into(), secs: 200, ..Default::default() } }
    fn song(id: i64, artist: &str, kept: bool) -> Song { Song { id, hit: hit(&id.to_string(), artist), path: None, kept, added: id } }
    fn ev(song: i64, artist: &str, days_ago: i64, what: &str) -> Event { Event { t: (100 - days_ago) * 86400, hour: 9, song, artist: artist.into(), what: what.into() } }
    fn keys(f: &[Find]) -> Vec<&str> { f.iter().map(|f| f.hit.key.as_str()).collect() }

    #[test]
    fn asks_about_what_you_like_now() {
        let s = [song(1, "A", true), song(2, "B", false), song(3, "C", true), song(4, "D", true), song(5, "E", false)];
        let e = [ev(1, "A", 90, "finish"), ev(2, "B", 1, "finish"), ev(3, "C", 1, "skip")];
        assert_eq!(seeds(&s, &e, 100 * 86400), [2, 1, 4], "lately beats long ago, skipped ones don't count, added ones fill up");
        assert!(seeds(&[], &[], 0).is_empty());
    }
    #[test]
    fn only_new_songs_that_fit() {
        let known = Known::new([hit("old", "X")].iter());
        let long = Hit { secs: 3000, ..hit("long", "L") };
        let lists = [
            (hit("s1", "S"), vec![hit("s1", "S"), hit("Old (Live)", "X, Y"), hit("a", "A"), hit("a2", "A"), hit("a3", "A"), long, hit("both", "B"), hit("no", "Bad")]),
            (hit("s2", "S"), vec![hit("both", "B")]),
        ];
        let f = mix(&lists, &known, &[ev(9, "Bad", 1, "skip"), ev(9, "Bad", 1, "skip")], 9);
        assert_eq!(keys(&f), ["both", "a", "a2"]);
        assert_eq!(f[0].why, "B · like s1");
    }
    #[test]
    fn knows_other_versions() {
        assert_eq!(ident("Song - Remastered 2011", "Ann & Bo"), ident("Song (Live)", "Ann"));
        assert_ne!(ident("(dream)", "a"), ident("(other)", "a"));
    }
}
