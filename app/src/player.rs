//! Playback runs on its own thread, so a busy interface never makes the sound stutter.
//! The next song is opened ahead of time (`Cue`), and this thread blends the two at the right moment.
use crate::stream::{Place, Reader, Stream};
use rodio::{Decoder, DeviceSinkBuilder, MixerDeviceSink, Player as Out, Source, mixer::Mixer};
use serde::Serialize;
use std::{f64::consts::FRAC_PI_2, fs::File, path::PathBuf, sync::{Arc, OnceLock, Weak, mpsc::{Receiver, RecvTimeoutError, Sender, channel}}, thread, time::{Duration, Instant}};

pub enum From { File(PathBuf), Net(Arc<Stream>) }
/// The number after the source is the length in seconds, as far as it is known.
pub enum Cmd { Load(i64, From, f64), Cue(i64, From, f64), Uncue, Play, Pause, Stop, Seek(f64), Volume(f32), Blend(f64) }

#[derive(Clone, Debug, Default, Serialize)]
pub struct Now {
    pub id: i64, pub playing: bool, pub pos: f64, pub total: f64, pub ended: bool, pub error: Option<String>,
    /// the cued song has just taken over from the one before
    pub switched: bool,
}

pub fn start(tell: impl Fn(Now) + Send + 'static) -> Sender<Cmd> {
    let (tx, rx) = channel();
    // the first time takes the system half a second, so that happens before anyone clicks a song
    thread::spawn(|| drop(speakers()));
    thread::Builder::new().name("player".into()).spawn(move || run(rx, tell, speakers)).expect("player thread");
    tx
}

/// Opened again for each song, so plugging in headphones is picked up.
fn speakers() -> anyhow::Result<(Mixer, Option<MixerDeviceSink>)> {
    let mut d = DeviceSinkBuilder::open_default_sink().map_err(|e| anyhow::anyhow!("no sound output: {e}"))?;
    d.log_on_drop(false);
    Ok((d.mixer().clone(), Some(d)))
}

/// When a song really starts and ends, in seconds. Many get quieter at the end or have silence there.
type Edges = Arc<OnceLock<(f64, f64)>>;
/// Not more than this is left out of a song.
const TAIL: f64 = 15.0;
const HEAD: f64 = 6.0;
/// `v` is how loud each tenth of a second is.
fn edges(v: &[f32]) -> (f64, f64) {
    let len = v.len() as f64 / 10.0;
    let mut sorted: Vec<f32> = v.iter().copied().filter(|x| *x > 1e-4).collect();
    if sorted.is_empty() { return (0.0, len) }
    sorted.sort_by(f32::total_cmp);
    let usual = sorted[sorted.len() / 2];
    let last = |x: f32| v.iter().rposition(|l| *l > usual * x).map_or(len, |i| (i + 1) as f64 / 10.0);
    // a long quiet ending belongs to the music, so then only real silence counts
    let end = Some(last(0.35)).filter(|e| len - e <= TAIL).unwrap_or_else(|| last(0.03).max(len - TAIL));
    let start = v.iter().position(|l| *l > usual * 0.05).map_or(0.0, |i| i as f64 / 10.0);
    (if start > HEAD { 0.0 } else { start }, end)
}
/// Listens through a whole song on the side, which takes about a second, as soon as all of it is here.
fn listen(path: Option<PathBuf>, net: Option<Arc<Stream>>, to: Weak<OnceLock<(f64, f64)>>) {
    thread::spawn(move || {
        while net.as_ref().is_some_and(|n| !n.done()) {
            if to.strong_count() == 0 || net.as_ref().is_some_and(|n| !n.usable()) { return }
            thread::sleep(Duration::from_millis(200));
        }
        let song: Box<dyn Source> = match (&path, net) {
            (Some(p), _) => { let Some(d) = File::open(p).ok().and_then(|f| Decoder::try_from(f).ok()) else { return }; Box::new(d) }
            (_, Some(n)) => { let r = Reader::new(n, None); let len = r.len(); let Ok(d) = Decoder::builder().with_data(r).with_byte_len(len).with_seekable(false).build() else { return }; Box::new(d) }
            _ => return,
        };
        let step = (song.sample_rate().get() as usize * song.channels().get() as usize / 10).max(1);
        let (mut v, mut sum, mut n) = (vec![], 0f32, 0);
        for x in song {
            (sum, n) = (sum + x * x, n + 1);
            if n == step { v.push((sum / n as f32).sqrt()); (sum, n) = (0.0, 0); if v.len() % 100 == 0 && to.strong_count() == 0 { return } }
        }
        if let Some(t) = to.upgrade() { let _ = t.set(edges(&v)); }
    });
}

/// A song that is open and has its own way out to the speakers. `base` is where in the song it was opened.
struct Deck { id: i64, out: Out, net: Option<Arc<Stream>>, total: f64, base: f64, whole: bool, edges: Edges, dev: Option<MixerDeviceSink> }
/// Closing a sound output can take most of a second. That happens on the side, so the next song never waits for it.
impl Drop for Deck { fn drop(&mut self) { if let Some(d) = self.dev.take() { thread::spawn(move || drop(d)); } } }
impl Deck {
    fn open(id: i64, from: From, secs: f64, at: Option<(f64, Place)>, edges: Option<Edges>, speakers: &impl Fn() -> anyhow::Result<(Mixer, Option<MixerDeviceSink>)>) -> Result<Self, String> {
        let net = if let From::Net(s) = &from { Some(s.clone()) } else { None };
        // A song that is still loading starts from its beginning. The decoder can only jump around in
        // it once all of it is here, because it has to look through the whole file for that.
        let whole = at.is_none() && net.as_ref().is_none_or(|s| s.done());
        let make = |whole: bool| -> anyhow::Result<Self> {
            let song: Box<dyn Source + Send> = match &from {
                From::File(p) => Box::new(Decoder::try_from(File::open(p)?)?),
                From::Net(s) => {
                    let r = Reader::new(s.clone(), at.map(|(_, p)| (p.head, p.from)));
                    let len = r.len();
                    let d = Decoder::builder().with_data(r).with_byte_len(len).with_seekable(whole).build()?;
                    match at { Some((s, p)) => Box::new(d.skip_duration(Duration::from_secs_f64((s - p.at).max(0.0)))), None => Box::new(d) }
                }
            };
            // the longer of the two: guessing short would cut the end off
            let total = if at.is_some() { secs } else { song.total_duration().map_or(0.0, |d| d.as_secs_f64()).max(secs) };
            let (mixer, dev) = speakers()?;
            let out = Out::connect_new(&mixer);
            out.pause();
            out.append(song);
            Ok(Self { id, out, net: net.clone(), total, base: at.map_or(0.0, |a| a.0), whole, edges: Default::default(), dev })
        };
        // a few files have what the decoder needs at their end, so those do have to load first
        let mut d = make(whole).or_else(|e| if whole || at.is_some() { Err(e) } else { make(true) }).map_err(|e| format!("Can’t play this song: {}", net.as_ref().and_then(|s| s.error()).unwrap_or(format!("{e:#}"))))?;
        match edges { Some(e) => d.edges = e, None => listen(if let From::File(p) = from { Some(p) } else { None }, d.net.clone(), Arc::downgrade(&d.edges)) }
        Ok(d)
    }
    fn pos(&self) -> f64 { self.base + self.out.get_pos().as_secs_f64() }
    /// Where the music ends.
    fn end(&self) -> f64 { self.edges.get().map_or(self.total, |e| e.1.min(self.total)) }
}

/// How loud the old and the new song are, `x` (0 to 1) of the way through. This curve keeps the
/// loudness even; a straight line would dip in the middle.
fn curve(x: f64) -> (f32, f32) { let a = x.clamp(0.0, 1.0) * FRAC_PI_2; (a.cos() as f32, a.sin() as f32) }
/// How long to blend: never more than a third of either song.
fn length(blend: f64, a: f64, b: f64) -> f64 { [a, b].iter().filter(|t| **t > 0.0).fold(blend, |m, t| m.min(t / 3.0)) }

/// A song on its way out.
struct Leaving { deck: Deck, since: Instant, secs: f64, from: f32 }
/// Long enough to avoid a click when a song is stopped or skipped.
const SHORT: f64 = 0.25;

fn run(rx: Receiver<Cmd>, tell: impl Fn(Now), speakers: impl Fn() -> anyhow::Result<(Mixer, Option<MixerDeviceSink>)>) {
    let (mut cur, mut cue, mut leaving) = (None::<Deck>, None::<Deck>, Vec::<Leaving>::new());
    let (mut id, mut vol, mut blend, mut gain) = (0, 0.64f32, 6.0f64, 1.0f32);
    // when the current song started to come in, and how long that takes
    let mut rise = None::<(Instant, f64)>;
    // where to jump to as soon as all of the song is here
    let mut jump = None::<f64>;
    // whether the next song is at its start
    let mut ready = false;
    let mut told = Instant::now();
    loop {
        let playing = cur.as_ref().is_some_and(|d| !d.out.is_paused());
        let left = cur.as_ref().map_or(f64::MAX, |d| d.end() - d.pos());
        let fine = !leaving.is_empty() || rise.is_some() || jump.is_some() || (playing && cue.is_some() && left < blend + 0.6);
        let cmd = if fine || playing {
            match rx.recv_timeout(Duration::from_millis(if fine { 15 } else { 250 })) { Ok(c) => Some(c), Err(RecvTimeoutError::Timeout) => None, Err(_) => return }
        } else { match rx.recv() { Ok(c) => Some(c), Err(_) => return } };

        let (mut error, mut switched, asked) = (None, false, cmd.is_some());
        macro_rules! out { () => { if let Some(deck) = cur.take() { if !deck.out.is_paused() { leaving.push(Leaving { deck, since: Instant::now(), secs: SHORT, from: gain }) } } } }
        // pausing or jumping in the middle of a blend ends it
        macro_rules! settle { () => { rise = None; gain = 1.0; for l in &mut leaving { if l.secs > SHORT { (l.from, l.since, l.secs) = (now_gain(l), Instant::now(), SHORT) } } } }
        match cmd {
            Some(Cmd::Load(i, from, secs)) => {
                out!();
                (cue, rise, gain, id, jump) = (None, None, 1.0, i, None);
                match Deck::open(i, from, secs, None, None, &speakers) { Ok(d) => { d.out.set_volume(vol); d.out.play(); cur = Some(d) } Err(e) => error = Some(e) }
            }
            // a song that can't be opened is simply not blended in: the normal way explains what is wrong
            Some(Cmd::Cue(i, from, secs)) => { ready = false; cue = if cur.is_some() { Deck::open(i, from, secs, None, None, &speakers).ok() } else { None } }
            Some(Cmd::Uncue) => cue = None,
            Some(Cmd::Play) => if let Some(d) = &cur { d.out.play() },
            Some(Cmd::Pause) => { settle!(); if let Some(d) = &cur { d.out.pause() } }
            Some(Cmd::Stop) => { out!(); (cue, rise, gain, id, jump) = (None, None, 1.0, 0, None) }
            Some(Cmd::Seek(s)) => { settle!(); let s = s.max(0.0); if let Some(d) = &cur {
                if d.whole && d.out.try_seek(Duration::from_secs_f64(s)).is_ok() { jump = None }
                else if let Some(n) = &d.net { if let Some(p) = n.place(s) { n.go(p.from) } jump = Some(s) }
            } }
            // hearing isn't linear: squaring makes the slider feel even
            Some(Cmd::Volume(v)) => vol = v.clamp(0.0, 1.0).powi(2),
            Some(Cmd::Blend(s)) => blend = s.clamp(0.0, 12.0),
            None => {}
        }

        if let (Some(s), Some(d)) = (jump, &cur) && let Some(n) = &d.net {
            // as soon as the part around that moment is here. Files without a list of parts have to load first
            let at = if n.done() { None } else { n.place(s) };
            if n.done() || at.is_some_and(|p| n.has(p.from, p.to)) {
                jump = None;
                if let Ok(new) = Deck::open(d.id, From::Net(n.clone()), d.total, at.map(|p| (s, p)), Some(d.edges.clone()), &speakers) {
                    if at.is_none() { let _ = new.out.try_seek(Duration::from_secs_f64(s)); }
                    new.out.set_volume(vol * gain);
                    if !d.out.is_paused() { new.out.play() }
                    out!();
                    cur = Some(new);
                }
            }
        }
        // the next song waits at the moment its music starts
        if blend > 0.0 && let Some(d) = &mut cue && d.whole && !ready && let Some((start, _)) = d.edges.get().copied() {
            ready = true;
            if start > 0.05 { let _ = d.out.try_seek(Duration::from_secs_f64(start)); }
        }

        let mut ended = cur.as_ref().is_some_and(|d| d.out.empty());
        // a dropped connection looks like the end of the song, but isn't
        if ended && let Some(e) = cur.as_ref().and_then(|d| d.net.as_ref()).and_then(|s| s.error()) {
            (ended, cur, cue, jump) = (false, None, None, None);
            error = Some(format!("The song stopped: {e}"));
        }
        if let (Some(a), Some(b)) = (&cur, &cue) {
            let secs = length(blend, a.total, b.total);
            let end = if blend > 0.0 { a.end() } else { a.total };
            if ended || (!a.out.is_paused() && end - a.pos() <= secs && jump.is_none()) {
                let (a, b) = (cur.take().unwrap(), cue.take().unwrap());
                if ended || secs < 0.05 { (rise, gain) = (None, 1.0) } else { (rise, gain) = (Some((Instant::now(), secs)), 0.0) }
                b.out.set_volume(vol * gain);
                b.out.play();
                // without blending, the old song just plays its last moment
                if !ended { leaving.push(Leaving { deck: a, since: Instant::now(), secs: secs.max(SHORT), from: 1.0 }) }
                (id, jump) = (b.id, None);
                cur = Some(b);
                (ended, switched) = (false, true);
            }
        }
        if ended { (cur, jump) = (None, None) }

        if let Some((t, secs)) = rise {
            let x = t.elapsed().as_secs_f64() / secs;
            gain = curve(x).1;
            if x >= 1.0 { (rise, gain) = (None, 1.0) }
        }
        if let Some(d) = &cur { d.out.set_volume(vol * gain) }
        leaving.retain(|l| { l.deck.out.set_volume(vol * now_gain(l)); l.since.elapsed().as_secs_f64() < l.secs && !l.deck.out.empty() });

        if asked || ended || switched || error.is_some() || told.elapsed() > Duration::from_millis(230) {
            told = Instant::now();
            tell(Now { id, playing: cur.as_ref().is_some_and(|d| !d.out.is_paused()), pos: jump.unwrap_or_else(|| cur.as_ref().map_or(0.0, Deck::pos)), total: cur.as_ref().map_or(0.0, |d| d.total), ended, error, switched });
        }
    }
}
fn now_gain(l: &Leaving) -> f32 { l.from * curve(l.since.elapsed().as_secs_f64() / l.secs).0 }

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, num::NonZero, sync::Mutex};

    /// A wav file with one steady tone, and silence before and after it.
    fn tone(name: &str, hz: f64, before: f64, secs: f64, after: f64) -> PathBuf {
        let n = ((before + secs + after) * 8000.0) as u32;
        let mut b = b"RIFF".to_vec();
        b.extend((36 + n * 2).to_le_bytes()); b.extend(b"WAVEfmt "); b.extend(16u32.to_le_bytes()); b.extend(1u16.to_le_bytes()); b.extend(1u16.to_le_bytes());
        b.extend(8000u32.to_le_bytes()); b.extend(16000u32.to_le_bytes()); b.extend(2u16.to_le_bytes()); b.extend(16u16.to_le_bytes()); b.extend(b"data"); b.extend((n * 2).to_le_bytes());
        for i in 0..n { let t = i as f64 / 8000.0; let on = if t >= before && t < before + secs { 12000.0 } else { 0.0 }; b.extend((((i as f64 / 8000.0 * hz * std::f64::consts::TAU).sin() * on) as i16).to_le_bytes()) }
        let p = std::env::temp_dir().join(format!("songjar-{}-{name}.wav", std::process::id()));
        fs::write(&p, b).unwrap();
        p
    }
    /// How much of one tone is in a piece of sound.
    fn level(s: &[f32], hz: f64) -> f64 {
        let (mut a, mut b) = (0.0, 0.0);
        for (i, v) in s.iter().enumerate() { let w = i as f64 / 8000.0 * hz * std::f64::consts::TAU; a += *v as f64 * w.cos(); b += *v as f64 * w.sin(); }
        (a * a + b * b).sqrt() * 2.0 / s.len() as f64
    }

    /// Plays two tones into a recording instead of the speakers, and listens to the change-over.
    #[test]
    fn blends_without_a_gap() {
        let (a, b) = (tone("a", 400.0, 0.0, 3.0, 0.0), tone("b", 1000.0, 0.0, 4.0, 0.0));
        check(a, b, 0.9);
    }
    /// The first song is silent for its last 1.5 seconds, and the second one for its first second.
    #[test]
    fn blends_over_silence() {
        check(tone("c", 400.0, 0.0, 3.0, 1.5), tone("d", 1000.0, 1.0, 4.0, 0.0), 0.9);
    }
    fn check(a: PathBuf, b: PathBuf, secs: f64) {
        let (mixer, mut sound) = rodio::mixer::mixer(NonZero::new(1).unwrap(), NonZero::new(8000).unwrap());
        let told = Arc::new(Mutex::new(Vec::<Now>::new()));
        let (tx, rx) = channel();
        let t = told.clone();
        let thread = thread::spawn(move || run(rx, move |n| t.lock().unwrap().push(n), move || Ok((mixer.clone(), None))));
        tx.send(Cmd::Volume(1.0)).unwrap();
        tx.send(Cmd::Blend(secs)).unwrap();
        tx.send(Cmd::Load(1, From::File(a.clone()), 0.0)).unwrap();
        tx.send(Cmd::Cue(2, From::File(b.clone()), 0.0)).unwrap();
        thread::sleep(Duration::from_millis(100));
        let (start, mut heard) = (Instant::now(), vec![]);
        while start.elapsed() < Duration::from_millis(4500) {
            while (heard.len() as f64) < start.elapsed().as_secs_f64() * 8000.0 { heard.push(sound.next().unwrap_or(0.0)) }
            thread::sleep(Duration::from_millis(2));
        }
        drop(tx);
        thread.join().unwrap();
        let _ = (fs::remove_file(a), fs::remove_file(b));

        let parts: Vec<(f64, f64)> = heard.chunks_exact(400).map(|c| (level(c, 400.0), level(c, 1000.0))).collect();
        let full = parts[10].0;
        assert!(full > 0.2 && parts[10].1 < 0.02, "only the first song at the start");
        let blend = parts.iter().filter(|p| p.0 > 0.1 * full && p.1 > 0.1 * full).count();
        assert!((10..=20).contains(&blend), "both are heard for about 0.9 seconds, not {}", blend as f64 * 0.05);
        for (i, p) in parts[2..80].iter().enumerate() { assert!((p.0 * p.0 + p.1 * p.1).sqrt() > 0.75 * full, "it gets quiet at {} s: {p:?}", (i + 2) as f64 * 0.05) }
        assert!(parts[75].1 > 0.9 * full && parts[75].0 < 0.02, "only the second song after that");
        let told = told.lock().unwrap();
        assert_eq!(told.iter().filter(|n| n.switched).map(|n| n.id).collect::<Vec<_>>(), [2]);
        assert!(!told.iter().any(|n| n.ended || n.error.is_some()));
    }
    #[test]
    fn finds_where_the_music_is() {
        let song = |parts: &[(usize, f32)]| parts.iter().flat_map(|(n, l)| vec![*l; *n]).collect::<Vec<_>>();
        assert_eq!(edges(&song(&[(10, 0.0), (500, 0.2), (50, 0.0)])), (1.0, 51.0), "silence on both sides");
        let fade: Vec<f32> = (0..80).map(|i| 0.2 * (1.0 - i as f32 / 80.0)).collect();
        let (_, end) = edges(&[song(&[(500, 0.2)]), fade].concat());
        assert!((54.0..56.5).contains(&end), "ends while it can still be heard: {end}");
        assert_eq!(edges(&song(&[(500, 0.2), (400, 0.02), (30, 0.0)])).1, 90.0, "a long quiet ending is music");
        assert_eq!(edges(&song(&[(200, 0.0)])), (0.0, 20.0));
    }
    /// Needs a file as YouTube sends it: SONG=file cargo test jumps_into -- --ignored
    #[test]
    #[ignore]
    fn jumps_into_a_song_that_is_still_loading() {
        let b = fs::read(std::env::var("SONG").unwrap()).unwrap();
        let sound = |r: Reader, skip: f64| { let len = r.len(); Decoder::builder().with_data(r).with_byte_len(len).with_seekable(false).build().unwrap().skip_duration(Duration::from_secs_f64(skip)).take(88200).collect::<Vec<f32>>() };
        let all = Stream::of(&b, &[(0, b.len())]);
        for s in [3.0, 47.3, 88.8] {
            let p = all.place(s).unwrap();
            // only the start and this one part are here
            let some = Stream::of(&b, &[(0, p.head as usize), (p.from as usize, p.to as usize)]);
            let (x, y) = (sound(Reader::new(all.clone(), None), s), sound(Reader::new(some, Some((p.head, p.from))), s - p.at));
            // how far apart the two are, in samples
            let power: f32 = (30000..34000).map(|i| x[i].powi(2)).sum();
            let (off, same) = (-15000i32..15000).step_by(2).map(|o| (o, (30000..34000).map(|i| x[i] * y[(i as i32 + o) as usize]).sum::<f32>() / power)).max_by(|a, b| a.1.total_cmp(&b.1)).unwrap();
            println!("{s} s: part {p:?}, same sound {same}, {:.1} ms apart", off as f64 / 88.2);
            assert!(same > 0.95);
        }
    }
    #[test]
    fn short_songs_blend_shorter() { assert_eq!((length(6.0, 200.0, 0.0), length(6.0, 200.0, 9.0), length(0.0, 200.0, 200.0)), (6.0, 3.0, 0.0)); }
}
