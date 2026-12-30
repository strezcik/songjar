#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod history;
mod jobs;
mod library;
mod mods;
mod net;
mod player;
mod settings;
mod sources;
mod stream;
mod tags;
mod tools;
mod update;

use chrono::{Local, Timelike};
use library::{Hit, Library};
use serde::Serialize;
use serde_json::{Value, json};
use std::{env, fs, path::{Path, PathBuf}, sync::{Arc, Mutex, atomic::{AtomicU64, Ordering}, mpsc::Sender}, thread, time::Duration};
use tauri::{AppHandle, Emitter, Manager, RunEvent, State, http};

/// Everything the commands share.
pub struct App {
    pub handle: AppHandle,
    pub dir: PathBuf,
    pub lib: Library,
    pub history: history::History,
    pub settings: Mutex<settings::Settings>,
    pub tools: tools::Tools,
    pub jobs: jobs::Jobs,
    pub updates: update::Updates,
    player: Mutex<Sender<player::Cmd>>,
    links: stream::Links,
    /// the song being streamed
    live: Mutex<Option<(String, Arc<stream::Stream>)>>,
    /// goes up with every song started or stopped, so a slow answer can tell it is too late
    turn: AtomicU64,
}
impl App {
    pub fn emit(&self, name: &str, v: impl Serialize + Clone) { let _ = self.handle.emit(name, v); }
    fn mods(&self) -> PathBuf { self.dir.join("mods") }
    fn play(&self, c: player::Cmd) { let _ = self.player.lock().unwrap().send(c); }
    /// Whatever was playing or loading is no longer wanted.
    fn new_turn(&self) -> u64 {
        if let Some((k, s)) = self.live.lock().unwrap().take() { self.links.done_with(k, s) }
        self.turn.fetch_add(1, Ordering::SeqCst) + 1
    }
    /// Nothing has been played since Songjar started.
    pub fn untouched(&self) -> bool { self.turn.load(Ordering::SeqCst) == 0 }
    fn missing(&self) -> Vec<i64> {
        self.lib.songs().unwrap_or_default().into_iter().filter(|s| s.path.is_none()).map(|s| s.id).collect()
    }
}

type S<'a> = State<'a, Arc<App>>;
type R<T> = Result<T, String>;
fn e(e: impl Into<anyhow::Error>) -> String { format!("{:#}", e.into()) }

#[tauri::command(async)]
fn load(app: S) -> R<Value> {
    Ok(json!({
        "songs": app.lib.songs().map_err(e)?,
        "playlists": app.lib.playlists().map_err(e)?,
        "settings": *app.settings.lock().unwrap(),
        "jobs": app.jobs.list(),
        "tools": app.tools.phase(),
        "update": *app.updates.status.lock().unwrap(),
        "sources": sources::all().iter().map(|s| json!({"id": s.id(), "name": s.name(), "about": s.about()})).collect::<Vec<_>>(),
        "version": env!("CARGO_PKG_VERSION"),
        "dir": app.dir,
    }))
}

#[tauri::command(async)]
fn search(app: S, source: String, query: String) -> R<Vec<Hit>> {
    if source == "spotdl" && app.tools.phase() == tools::Phase::Ready {
        let app = app.inner().clone();
        thread::spawn(move || if let Ok(t) = app.tools.wait() { sources::ytdlp::warm(&t) });
    }
    let mut hits = sources::get(&source).ok_or("no such source")?.search(query.trim()).map_err(e)?;
    hits.retain(|h| h.secs <= sources::LONGEST);
    Ok(hits)
}

#[tauri::command(async)]
fn song_add(app: S, hit: Hit) -> R<library::Song> {
    if sources::get(&hit.source).is_none() || hit.key.is_empty() || hit.title.is_empty() { return Err("that song is missing its source, key or title".into()) }
    let id = app.lib.add(&hit, None).map_err(e)?;
    let s = app.lib.song(id).map_err(e)?.ok_or("couldn’t add it")?;
    if s.path.is_none() && app.settings.lock().unwrap().save_all { app.jobs.add(&app, &[id], false) }
    Ok(s)
}

/// Gives search results an id, so they can be played without adding them.
#[tauri::command(async)]
fn songs_hear(app: S, hits: Vec<Hit>) -> R<Vec<library::Song>> { hits.iter().take(100).map(|h| app.lib.hear(h).map_err(e)).collect() }

/// Gets a song ready before it is clicked. Answers once it has been looked up;
/// the audio follows in the background.
#[tauri::command(async)]
fn prepare(app: S, hit: Hit) -> bool {
    let Some(link) = app.links.prepare(&hit, &app.tools) else { return false };
    let app = app.inner().clone();
    thread::spawn(move || app.links.load(&hit, link));
    true
}

/// Deletes the saved file, but only one that Songjar downloaded itself.
fn drop_file(app: &App, id: i64) -> R<()> {
    let Some(s) = app.lib.song(id).map_err(e)? else { return Ok(()) };
    if let Some(p) = s.path.filter(|_| s.hit.source != "file") {
        if Path::new(&p).exists() { fs::remove_file(&p).map_err(e)? }
        // leaves no empty artist folder behind; does nothing if it isn't empty
        if let Some(d) = Path::new(&p).parent() { let _ = fs::remove_dir(d); }
    }
    Ok(())
}

#[tauri::command(async)]
fn song_remove(app: S, id: i64) -> R<()> {
    app.jobs.cancel(id);
    drop_file(&app, id)?;
    app.lib.remove(id).map_err(e)
}

#[tauri::command(async)]
fn song_unsave(app: S, id: i64) -> R<()> {
    if app.lib.song(id).map_err(e)?.is_some_and(|s| s.hit.source == "file") { return Err("this is your own file, so Songjar won’t delete it".into()) }
    drop_file(&app, id)?;
    app.lib.set_path(id, None).map_err(e)
}

#[tauri::command(async)]
fn save(app: S, ids: Vec<i64>, now: bool) { app.jobs.add(&app, &ids, now) }

#[tauri::command(async)]
fn playlist_new(app: S, name: String, icon: String, color: String) -> R<i64> { app.lib.playlist_new(&name, &icon, &color).map_err(e) }
#[tauri::command(async)]
fn playlist_edit(app: S, id: i64, name: Option<String>, icon: Option<String>, color: Option<String>) -> R<()> {
    app.lib.playlist_edit(id, name.as_deref(), icon.as_deref(), color.as_deref()).map_err(e)
}
#[tauri::command(async)]
fn playlist_delete(app: S, id: i64) -> R<()> { app.lib.playlist_delete(id).map_err(e) }
#[tauri::command(async)]
fn playlist_set(app: S, id: i64, songs: Vec<i64>) -> R<()> { app.lib.playlist_set(id, &songs).map_err(e) }

/// Starts a song: from its file if it is saved, otherwise straight from the internet.
/// Returns false if something else was started or stopped in the meantime.
#[tauri::command(async)]
fn play(app: S, id: i64) -> R<bool> {
    let turn = app.new_turn();
    let s = app.lib.song(id).map_err(e)?.ok_or("that song was removed")?;
    if let Some(p) = &s.path {
        if Path::new(p).exists() { app.play(player::Cmd::Load(id, player::From::File(p.into()))); return Ok(true) }
        if s.hit.source == "file" { return Err("the file has been moved or deleted".into()) }
        app.lib.set_path(id, None).map_err(e)?;
    }
    app.play(player::Cmd::Stop);
    let open = || {
        let l = app.links.get(&s.hit, &app.tools, false)?;
        while l.from > stream::seconds() && app.turn.load(Ordering::SeqCst) == turn { thread::sleep(Duration::from_millis(60)) }
        // clicking something else meanwhile means this one is never started
        if app.turn.load(Ordering::SeqCst) != turn { anyhow::bail!("stopped") }
        stream::Stream::open(&l.url)
    };
    let live = match app.links.take(&s.hit).map_or_else(&open, Ok) {
        // the link may have run out, so ask for a new one once
        Err(_) if app.turn.load(Ordering::SeqCst) == turn && net::online() => { app.links.forget(&s.hit); open() }
        r => r,
    };
    if app.turn.load(Ordering::SeqCst) != turn { if let Ok(l) = live { l.cancel() } return Ok(false) }
    let live = live.map_err(|x| if net::online() { e(x) } else { "You’re offline, and this song isn’t saved on this computer".into() })?;
    *app.live.lock().unwrap() = Some((stream::key(&s.hit), live.clone()));
    app.play(player::Cmd::Load(id, player::From::Net(live)));
    Ok(true)
}

#[tauri::command(async)]
fn control(app: S, what: String, value: Option<f64>) {
    let v = value.unwrap_or(0.0);
    app.play(match what.as_str() {
        "play" => player::Cmd::Play,
        "pause" => player::Cmd::Pause,
        "seek" => player::Cmd::Seek(v),
        "volume" => player::Cmd::Volume(v as f32),
        _ => { app.new_turn(); player::Cmd::Stop }
    })
}

#[tauri::command(async)]
fn log(app: S, id: i64, what: String) -> R<()> {
    let Some(s) = app.lib.song(id).map_err(e)? else { return Ok(()) };
    let now = Local::now();
    app.history.log(&history::Event { t: now.timestamp(), hour: now.hour(), song: id, artist: s.hit.artist, what }).map_err(e)
}
#[tauri::command(async)]
fn suggest(app: S) -> R<Vec<history::Pick>> {
    let (now, w) = (Local::now(), app.settings.lock().unwrap().weights);
    Ok(history::suggest(&app.lib.songs().map_err(e)?, &app.history.read(), w, now.timestamp(), now.hour()))
}
#[tauri::command(async)]
fn history_clear(app: S) -> R<()> { app.lib.forget_heard().map_err(e)?; app.history.clear().map_err(e) }

#[tauri::command(async)]
fn settings_set(app: S, patch: Value) -> R<()> {
    let save_all = patch["save_all"] == true;
    {
        let mut s = app.settings.lock().unwrap();
        let mut new = s.clone();
        new.patch(patch).map_err(e)?;
        new.save(&app.dir.join("settings.json")).map_err(e)?;
        *s = new;
    }
    if save_all { app.jobs.add(&app, &app.missing(), false) }
    Ok(())
}

/// Adds every audio file in a folder. The files stay where they are.
#[tauri::command(async)]
fn import(app: S, folder: PathBuf) -> R<usize> {
    let (mut todo, mut n) = (vec![folder], 0);
    while let Some(d) = todo.pop() {
        for f in fs::read_dir(&d).map_err(e)?.flatten() {
            let (p, Ok(kind)) = (f.path(), f.file_type()) else { continue };
            if kind.is_dir() { todo.push(p) } else if sources::is_audio(&p) {
                app.lib.add(&tags::read(&p), Some(&p.to_string_lossy())).map_err(e)?;
                n += 1;
            }
        }
    }
    Ok(n)
}

#[tauri::command(async)]
fn show(app: S, what: String) -> R<()> {
    if what == "discord" { return tauri_plugin_opener::open_url("https://discord.gg/3kR3CpqBBH", None::<&str>).map_err(e) }
    let p = match what.as_str() { "music" => app.settings.lock().unwrap().music_dir.clone(), "mods" => app.mods(), _ => app.dir.clone() };
    fs::create_dir_all(&p).map_err(e)?;
    tauri_plugin_opener::open_path(p, None::<&str>).map_err(e)
}

#[tauri::command(async)]
fn tools_retry(app: S) { app.tools.setup(|p| app.emit("tools", p.clone())) }

#[tauri::command]
async fn update_check(h: AppHandle, app: S<'_>) -> R<()> { app.updates.check(&h, &app, false).await; Ok(()) }
#[tauri::command(async)]
fn update_now(h: AppHandle, app: S) { if app.updates.install(true) { h.restart() } }

#[tauri::command(async)]
fn mods_list(app: S) -> Vec<mods::Mod> { mods::list(&app.mods()) }
#[tauri::command(async)]
fn mod_code(app: S, id: String) -> R<mods::Code> { mods::code(&app.mods(), &id).map_err(e) }
#[tauri::command(async)]
fn mod_new(app: S, name: String) -> R<String> { mods::create(&app.mods(), &name).map_err(e) }
#[tauri::command(async)]
fn mods_stamp(app: S) -> String { let ids = app.settings.lock().unwrap().mods.clone(); mods::stamp(&app.mods(), &ids).to_string() }
/// For mods: web pages often refuse requests from an app's interface, so Rust makes them.
#[tauri::command(async)]
fn fetch_json(url: String) -> R<Value> {
    if !url.starts_with("https://") { return Err("only https links work here".into()) }
    net::get_json(&url).map_err(e)
}

/// cover://localhost/12 is the picture inside song 12.
fn cover(app: &App, path: &str) -> Option<Vec<u8>> {
    let id = path.trim_start_matches('/').parse().ok()?;
    tags::cover(Path::new(&app.lib.song(id).ok()??.path?))
}

fn setup(h: &AppHandle) -> anyhow::Result<Arc<App>> {
    // SONGJAR_HOME keeps everything in one folder: handy for testing, or on a USB stick
    let home = env::var_os("SONGJAR_HOME").map(PathBuf::from);
    let dir = match &home { Some(p) => p.clone(), None => h.path().app_data_dir()? };
    let music = match &home { Some(p) => p.join("music"), None => h.path().audio_dir()?.join("Songjar") };
    fs::create_dir_all(dir.join("mods"))?;
    let _ = fs::remove_dir_all(dir.join("tmp"));
    let settings = settings::Settings::load(&dir.join("settings.json"), music);
    let configured = h.config().plugins.0.get("updater").and_then(|u| u["pubkey"].as_str()).is_some_and(|k| !k.is_empty());
    let tell = h.clone();
    let player = player::start(move |n| { let _ = tell.emit("player", n); });
    let _ = player.send(player::Cmd::Volume(settings.volume));
    let app = Arc::new(App {
        handle: h.clone(),
        lib: Library::open(&dir.join("library.db"))?,
        history: history::History(dir.join("history.jsonl")),
        tools: tools::Tools::new(dir.join("tools")),
        settings: Mutex::new(settings),
        jobs: Default::default(),
        updates: update::Updates::new(configured),
        player: Mutex::new(player),
        links: Default::default(),
        live: Default::default(),
        turn: Default::default(),
        dir,
    });
    jobs::start(app.clone());
    let a = app.clone();
    thread::spawn(move || loop { thread::sleep(Duration::from_secs(60)); sources::ytdlp::tidy(); a.links.tidy() });
    let a = app.clone();
    thread::spawn(move || {
        a.tools.setup(|p| a.emit("tools", p.clone()));
        if a.settings.lock().unwrap().save_all { a.jobs.add(&a, &a.missing(), false) }
    });
    if app.settings.lock().unwrap().auto_update {
        let (a, h) = (app.clone(), h.clone());
        tauri::async_runtime::spawn(async move { a.updates.check(&h, &a, true).await });
    }
    Ok(app)
}

fn main() {
    let mut b = tauri::Builder::default();
    // a copy with its own folder may run next to the normal one
    if let Some(home) = env::var_os("SONGJAR_HOME") {
        // two copies can't share the folder where Windows keeps the interface's data
        // SAFETY: nothing else is running yet, so no other thread can be reading the environment
        unsafe { env::set_var("WEBVIEW2_USER_DATA_FOLDER", PathBuf::from(home).join("webview")) }
    } else {
        b = b.plugin(tauri_plugin_single_instance::init(|h, _, _| if let Some(w) = h.get_webview_window("main") { let _ = w.unminimize(); let _ = w.set_focus(); }));
    }
    b
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .register_asynchronous_uri_scheme_protocol("cover", |ctx, req, res| {
            let app = ctx.app_handle().state::<Arc<App>>().inner().clone();
            thread::spawn(move || {
                let r = http::Response::builder();
                res.respond(match cover(&app, req.uri().path()) {
                    Some(b) => r.header("cache-control", "max-age=3600").body(b),
                    None => r.status(404).body(vec![]),
                }.unwrap());
            });
        })
        .setup(|a| { let app = setup(a.handle())?; a.manage(app); Ok(()) })
        .invoke_handler(tauri::generate_handler![
            load, search, songs_hear, prepare, song_add, song_remove, song_unsave, save, playlist_new, playlist_edit, playlist_delete, playlist_set, play, control, log, suggest,
            history_clear, settings_set, import, show, tools_retry, update_check, update_now, mods_list, mod_code, mod_new, mods_stamp, fetch_json
        ])
        .build(tauri::generate_context!())
        .expect("Songjar couldn't start")
        .run(|h, ev| if let RunEvent::Exit = ev { h.state::<Arc<App>>().updates.install(false); });
}
