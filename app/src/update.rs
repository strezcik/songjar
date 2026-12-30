//! Looks for a new version in the GitHub releases every time Songjar starts, unless there is no
//! internet. It is downloaded, installed and opened right away. If music has been started by then,
//! it waits until Songjar closes instead. The updater refuses anything not signed with the project's key.
//! It is switched on by filling in `plugins.updater` in tauri.conf.json (see the README).
use crate::App;
use serde::Serialize;
use std::sync::Mutex;
use tauri::AppHandle;
use tauri_plugin_updater::{Error, Update, UpdaterExt};

#[derive(Clone, Debug, Serialize)]
#[serde(tag = "state", rename_all = "lowercase")]
pub enum Status { Unset, Current, Checking, Offline, Loading { version: String, done: u64, total: u64 }, Ready { version: String }, Failed { error: String } }

pub struct Updates { pub status: Mutex<Status>, waiting: Mutex<Option<(Update, Vec<u8>)>> }

impl Updates {
    pub fn new(configured: bool) -> Self {
        Self { status: Mutex::new(if configured { Status::Current } else { Status::Unset }), waiting: Mutex::new(None) }
    }
    fn set(&self, app: &App, s: Status) {
        app.emit("update", s.clone());
        *self.status.lock().unwrap() = s;
    }
    pub async fn check(&self, h: &AppHandle, app: &App, starting: bool) {
        if matches!(*self.status.lock().unwrap(), Status::Unset | Status::Checking | Status::Loading { .. } | Status::Ready { .. }) { return }
        self.set(app, Status::Checking);
        let r = async {
            let Some(u) = h.updater()?.check().await? else { return Ok(Status::Current) };
            let version = u.version.clone();
            let (mut done, mut told) = (0u64, 0u64);
            self.set(app, Status::Loading { version: version.clone(), done, total: 0 });
            let bytes = u.download(|n, total| {
                done += n as u64;
                if done - told > 300_000 { told = done; self.set(app, Status::Loading { version: version.clone(), done, total: total.unwrap_or(0) }) }
            }, || {}).await?;
            *self.waiting.lock().unwrap() = Some((u, bytes));
            Ok::<_, tauri_plugin_updater::Error>(Status::Ready { version })
        }.await;
        let ready = matches!(r, Ok(Status::Ready { .. }));
        self.set(app, r.unwrap_or_else(|e| match e {
            Error::Reqwest(e) if e.is_connect() || e.is_timeout() => Status::Offline,
            e => Status::Failed { error: e.to_string() },
        }));
        if ready && starting && app.untouched() && self.install(true) { h.restart() }
    }
    /// Called when the app closes, or from the "Restart now" button.
    pub fn install(&self, restart: bool) -> bool {
        let Some((u, bytes)) = self.waiting.lock().unwrap().take() else { return false };
        u.restart_after_install(restart).install(bytes).is_ok()
    }
}
