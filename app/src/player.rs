//! Playback runs on its own thread, so a busy interface never makes the sound stutter.
//! The next song is opened ahead of time (`Cue`), and this thread blends the two at the right moment.
use crate::stream::{Reader, Stream};
use rodio::{Decoder, DeviceSinkBuilder, MixerDeviceSink, Player as Out, Source, mixer::Mixer};
use serde::Serialize;
use std::{f64::consts::FRAC_PI_2, fs::File, path::PathBuf, sync::{Arc, mpsc::{Receiver, RecvTimeoutError, Sender, channel}}, thread, time::{Duration, Instant}};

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
    thread::Builder::new().name("player".into()).spawn(move || run(rx, tell, speakers)).expect("player thread");
    tx
}

/// Opened again for each song, so plugging in headphones is picked up.
fn speakers() -> anyhow::Result<(Mixer, Option<MixerDeviceSink>)> {
    let mut d = DeviceSinkBuilder::open_default_sink().map_err(|e| anyhow::anyhow!("no sound output: {e}"))?;
    d.log_on_drop(false);
    Ok((d.mixer().clone(), Some(d)))
}

/// A song that is open and has its own way out to the speakers.
struct Deck { id: i64, out: Out, net: Option<Arc<Stream>>, total: f64, _dev: Option<MixerDeviceSink> }
impl Deck {
    fn open(id: i64, from: From, secs: f64, speakers: &impl Fn() -> anyhow::Result<(Mixer, Option<MixerDeviceSink>)>) -> Result<Self, String> {
        let net = if let From::Net(s) = &from { Some(s.clone()) } else { None };
        let make = || -> anyhow::Result<Self> {
            let song: Box<dyn Source + Send> = match &from {
                From::File(p) => Box::new(Decoder::try_from(File::open(p)?)?),
                From::Net(s) => Box::new(Decoder::builder().with_data(Reader { from: s.clone(), pos: 0 }).with_byte_len(s.len()).with_seekable(true).build()?),
            };
            // the longer of the two: guessing short would cut the end off
            let total = song.total_duration().map_or(0.0, |d| d.as_secs_f64()).max(secs);
            let (mixer, dev) = speakers()?;
            let out = Out::connect_new(&mixer);
            out.pause();
            out.append(song);
            Ok(Self { id, out, net: net.clone(), total, _dev: dev })
        };
        make().map_err(|e| format!("Can’t play this song: {}", net.as_ref().and_then(|s| s.error()).unwrap_or(format!("{e:#}"))))
    }
    fn pos(&self) -> f64 { self.out.get_pos().as_secs_f64() }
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
    let mut told = Instant::now();
    loop {
        let playing = cur.as_ref().is_some_and(|d| !d.out.is_paused());
        let left = cur.as_ref().map_or(f64::MAX, |d| d.total - d.pos());
        let fine = !leaving.is_empty() || rise.is_some() || (playing && cue.is_some() && left < blend + 0.6);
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
                (cue, rise, gain, id) = (None, None, 1.0, i);
                match Deck::open(i, from, secs, &speakers) { Ok(d) => { d.out.set_volume(vol); d.out.play(); cur = Some(d) } Err(e) => error = Some(e) }
            }
            // a song that can't be opened is simply not blended in: the normal way explains what is wrong
            Some(Cmd::Cue(i, from, secs)) => cue = if cur.is_some() { Deck::open(i, from, secs, &speakers).ok() } else { None },
            Some(Cmd::Uncue) => cue = None,
            Some(Cmd::Play) => if let Some(d) = &cur { d.out.play() },
            Some(Cmd::Pause) => { settle!(); if let Some(d) = &cur { d.out.pause() } }
            Some(Cmd::Stop) => { out!(); (cue, rise, gain, id) = (None, None, 1.0, 0) }
            Some(Cmd::Seek(s)) => { settle!(); if let Some(d) = &cur { let _ = d.out.try_seek(Duration::from_secs_f64(s.max(0.0))); } }
            // hearing isn't linear: squaring makes the slider feel even
            Some(Cmd::Volume(v)) => vol = v.clamp(0.0, 1.0).powi(2),
            Some(Cmd::Blend(s)) => blend = s.clamp(0.0, 12.0),
            None => {}
        }

        let mut ended = cur.as_ref().is_some_and(|d| d.out.empty());
        // a dropped connection looks like the end of the song, but isn't
        if ended && let Some(e) = cur.as_ref().and_then(|d| d.net.as_ref()).and_then(|s| s.error()) {
            (ended, cur, cue) = (false, None, None);
            error = Some(format!("The song stopped: {e}"));
        }
        if let (Some(a), Some(b)) = (&cur, &cue) {
            let secs = length(blend, a.total, b.total);
            if ended || (!a.out.is_paused() && a.total - a.pos() <= secs) {
                let (a, b) = (cur.take().unwrap(), cue.take().unwrap());
                if ended || secs < 0.05 { (rise, gain) = (None, 1.0) } else { (rise, gain) = (Some((Instant::now(), secs)), 0.0) }
                b.out.set_volume(vol * gain);
                b.out.play();
                // without blending, the old song just plays its last moment
                if !ended { leaving.push(Leaving { deck: a, since: Instant::now(), secs: secs.max(SHORT), from: 1.0 }) }
                id = b.id;
                cur = Some(b);
                (ended, switched) = (false, true);
            }
        }
        if ended { cur = None }

        if let Some((t, secs)) = rise {
            let x = t.elapsed().as_secs_f64() / secs;
            gain = curve(x).1;
            if x >= 1.0 { (rise, gain) = (None, 1.0) }
        }
        if let Some(d) = &cur { d.out.set_volume(vol * gain) }
        leaving.retain(|l| { l.deck.out.set_volume(vol * now_gain(l)); l.since.elapsed().as_secs_f64() < l.secs && !l.deck.out.empty() });

        if asked || ended || switched || error.is_some() || told.elapsed() > Duration::from_millis(230) {
            told = Instant::now();
            tell(Now { id, playing: cur.as_ref().is_some_and(|d| !d.out.is_paused()), pos: cur.as_ref().map_or(0.0, Deck::pos), total: cur.as_ref().map_or(0.0, |d| d.total), ended, error, switched });
        }
    }
}
fn now_gain(l: &Leaving) -> f32 { l.from * curve(l.since.elapsed().as_secs_f64() / l.secs).0 }

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, num::NonZero, sync::Mutex};

    /// A wav file with one steady tone.
    fn tone(name: &str, hz: f64, secs: f64) -> PathBuf {
        let n = (secs * 8000.0) as u32;
        let mut b = b"RIFF".to_vec();
        b.extend((36 + n * 2).to_le_bytes()); b.extend(b"WAVEfmt "); b.extend(16u32.to_le_bytes()); b.extend(1u16.to_le_bytes()); b.extend(1u16.to_le_bytes());
        b.extend(8000u32.to_le_bytes()); b.extend(16000u32.to_le_bytes()); b.extend(2u16.to_le_bytes()); b.extend(16u16.to_le_bytes()); b.extend(b"data"); b.extend((n * 2).to_le_bytes());
        for i in 0..n { b.extend((((i as f64 / 8000.0 * hz * std::f64::consts::TAU).sin() * 12000.0) as i16).to_le_bytes()) }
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
        let (a, b) = (tone("a", 400.0, 3.0), tone("b", 1000.0, 4.0));
        let (mixer, mut sound) = rodio::mixer::mixer(NonZero::new(1).unwrap(), NonZero::new(8000).unwrap());
        let told = Arc::new(Mutex::new(Vec::<Now>::new()));
        let (tx, rx) = channel();
        let t = told.clone();
        let thread = thread::spawn(move || run(rx, move |n| t.lock().unwrap().push(n), move || Ok((mixer.clone(), None))));
        tx.send(Cmd::Volume(1.0)).unwrap();
        tx.send(Cmd::Blend(0.9)).unwrap();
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
    fn short_songs_blend_shorter() { assert_eq!((length(6.0, 200.0, 0.0), length(6.0, 200.0, 9.0), length(0.0, 200.0, 200.0)), (6.0, 3.0, 0.0)); }
}
