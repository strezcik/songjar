//! Playback runs on its own thread, so a busy interface never makes the sound stutter.
use crate::stream::{Reader, Stream};
use rodio::{Decoder, DeviceSinkBuilder, MixerDeviceSink, Player as Out, Source};
use serde::Serialize;
use std::{fs::File, path::PathBuf, sync::{Arc, mpsc::{Receiver, RecvTimeoutError, Sender, channel}}, thread, time::Duration};

pub enum From { File(PathBuf), Net(Arc<Stream>) }
pub enum Cmd { Load(i64, From), Play, Pause, Stop, Seek(f64), Volume(f32) }

#[derive(Clone, Debug, Default, Serialize)]
pub struct Now { pub id: i64, pub playing: bool, pub pos: f64, pub ended: bool, pub error: Option<String> }

pub fn start(tell: impl Fn(Now) + Send + 'static) -> Sender<Cmd> {
    let (tx, rx) = channel();
    thread::Builder::new().name("player".into()).spawn(move || run(rx, tell)).expect("player thread");
    tx
}

fn open(from: &From, dev: &mut Option<MixerDeviceSink>, vol: f32) -> anyhow::Result<Out> {
    let song: Box<dyn Source + Send> = match from {
        From::File(p) => Box::new(Decoder::try_from(File::open(p)?)?),
        From::Net(s) => Box::new(Decoder::builder().with_data(Reader { from: s.clone(), pos: 0 }).with_byte_len(s.len()).with_seekable(true).build()?),
    };
    // opened again for each song, so plugging in headphones is picked up
    *dev = None;
    let mut d = DeviceSinkBuilder::open_default_sink().map_err(|e| anyhow::anyhow!("no sound output: {e}"))?;
    d.log_on_drop(false);
    let out = Out::connect_new(d.mixer());
    out.set_volume(vol);
    out.append(song);
    *dev = Some(d);
    Ok(out)
}

fn run(rx: Receiver<Cmd>, tell: impl Fn(Now)) {
    let (mut dev, mut out, mut id, mut vol, mut net) = (None, None::<Out>, 0, 0.64, None::<Arc<Stream>>);
    loop {
        let cmd = match &out {
            Some(o) if !o.is_paused() => match rx.recv_timeout(Duration::from_millis(250)) { Ok(c) => Some(c), Err(RecvTimeoutError::Timeout) => None, Err(_) => return },
            _ => match rx.recv() { Ok(c) => Some(c), Err(_) => return },
        };
        let mut error = None;
        match cmd {
            Some(Cmd::Load(i, from)) => {
                out = None;
                id = i;
                net = if let From::Net(s) = &from { Some(s.clone()) } else { None };
                match open(&from, &mut dev, vol) { Ok(o) => out = Some(o), Err(e) => error = Some(format!("Can’t play this song: {}", net.as_ref().and_then(|s| s.error()).unwrap_or(format!("{e:#}")))) }
            }
            Some(Cmd::Play) => if let Some(o) = &out { o.play() },
            Some(Cmd::Pause) => if let Some(o) = &out { o.pause() },
            Some(Cmd::Stop) => { out = None; dev = None; net = None; id = 0 }
            Some(Cmd::Seek(s)) => if let Some(o) = &out { let _ = o.try_seek(Duration::from_secs_f64(s.max(0.0))); },
            // hearing isn't linear: squaring makes the slider feel even
            Some(Cmd::Volume(v)) => { vol = v.clamp(0.0, 1.0).powi(2); if let Some(o) = &out { o.set_volume(vol) } continue }
            None => {}
        }
        let mut ended = out.as_ref().is_some_and(|o| o.empty());
        if ended {
            out = None;
            // a dropped connection looks like the end of the song, but isn't
            if let Some(e) = net.take().and_then(|s| s.error()) { ended = false; error = Some(format!("The song stopped: {e}")) }
        }
        tell(Now { id, playing: out.as_ref().is_some_and(|o| !o.is_paused()), pos: out.as_ref().map_or(0.0, |o| o.get_pos().as_secs_f64()), ended, error });
    }
}
