use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::{fs, path::{Path, PathBuf}};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub music_dir: PathBuf,
    /// Save every song as soon as it is added
    pub save_all: bool,
    pub sources: Vec<String>,
    /// How much each reason counts in suggestions: artist, time of day, not heard lately
    pub weights: [f64; 3],
    /// Ask YouTube Music for new songs similar to the ones you play
    pub discover: bool,
    /// How many seconds songs overlap, 0 to 12
    pub crossfade: f64,
    pub cozy: bool,
    pub theme: String,
    /// Ground, panel, text, accent and corner of the "Mine" theme
    pub colors: Vec<String>,
    pub mods: Vec<String>,
    pub reload_mods: bool,
    pub auto_update: bool,
    pub volume: f32,
}
impl Default for Settings {
    fn default() -> Self {
        Self { music_dir: PathBuf::new(), save_all: true, sources: vec!["spotdl".into(), "archive".into()], weights: [7., 4., 3.], discover: true, crossfade: 6.0, cozy: false, theme: "Cherry".into(), colors: ["#1b2430", "#26313f", "#eef0e8", "#ff9f7a", "10px"].map(String::from).into(), mods: vec![], reload_mods: false, auto_update: true, volume: 0.8 }
    }
}
impl Settings {
    pub fn load(file: &Path, music: PathBuf) -> Self {
        let mut s: Self = fs::read_to_string(file).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
        if s.music_dir.as_os_str().is_empty() { s.music_dir = music }
        s
    }
    pub fn save(&self, file: &Path) -> Result<()> {
        let tmp = file.with_extension("tmp");
        fs::write(&tmp, serde_json::to_string_pretty(self)?)?;
        fs::rename(tmp, file)?;
        Ok(())
    }
    /// Changes only the fields named in `patch`.
    pub fn patch(&mut self, patch: serde_json::Value) -> Result<()> {
        let mut v = serde_json::to_value(&*self)?;
        if let (Some(v), serde_json::Value::Object(p)) = (v.as_object_mut(), patch) { v.extend(p) }
        *self = serde_json::from_value(v)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn patch_keeps_the_rest_and_refuses_nonsense() {
        let mut s = Settings::default();
        s.patch(serde_json::json!({"cozy": true})).unwrap();
        assert!(s.cozy && s.save_all);
        assert!(s.patch(serde_json::json!({"cozy": "maybe"})).is_err());
        assert!(s.cozy);
    }
}
