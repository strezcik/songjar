//! Mods are folders with a mod.json, and optionally a theme.css and a mod.js.
//! They run inside the app with the same abilities as the app, so each one is off until switched on.
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::{fs, path::{Path, PathBuf}, time::UNIX_EPOCH};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Mod {
    #[serde(skip_deserializing)]
    pub id: String,
    pub name: String,
    pub version: String,
    pub author: String,
    pub about: String,
    #[serde(skip_deserializing)]
    pub error: Option<String>,
}
#[derive(Serialize)]
pub struct Code { pub css: String, pub js: String }

fn valid(id: &str) -> bool { !id.is_empty() && id.len() <= 60 && id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-') }
fn dir(root: &Path, id: &str) -> Result<PathBuf> { if valid(id) { Ok(root.join(id)) } else { bail!("a mod folder can only use a-z, 0-9 and -") } }

pub fn list(root: &Path) -> Vec<Mod> {
    let mut v: Vec<Mod> = fs::read_dir(root).into_iter().flatten().flatten().filter(|e| e.path().is_dir()).filter_map(|e| {
        let id = e.file_name().to_string_lossy().to_string();
        let r = dir(root, &id).and_then(|d| Ok(fs::read_to_string(d.join("mod.json")).context("there is no mod.json")?))
            .and_then(|t| serde_json::from_str::<Mod>(&t).context("mod.json has a mistake"));
        Some(match r {
            Ok(m) => Mod { name: if m.name.is_empty() { id.clone() } else { m.name.clone() }, id, ..m },
            Err(e) => Mod { name: id.clone(), id, error: Some(format!("{e:#}")), ..Default::default() },
        })
    }).collect();
    v.sort_by_key(|m| m.name.to_lowercase());
    v
}

pub fn code(root: &Path, id: &str) -> Result<Code> {
    let d = dir(root, id)?;
    let read = |n: &str| fs::read_to_string(d.join(n)).unwrap_or_default();
    Ok(Code { css: read("theme.css"), js: read("mod.js") })
}

/// Changes whenever a file of one of these mods changes.
pub fn stamp(root: &Path, ids: &[String]) -> u128 {
    ids.iter().filter(|i| valid(i)).flat_map(|i| ["mod.json", "theme.css", "mod.js"].map(|f| root.join(i).join(f)))
        .filter_map(|p| p.metadata().ok()?.modified().ok()?.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_millis()).sum()
}

/// Makes a new mod from the starter template and returns its id.
pub fn create(root: &Path, name: &str) -> Result<String> {
    let words: Vec<String> = name.to_lowercase().split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).map(String::from).collect();
    let base = words.join("-").chars().take(50).collect::<String>().trim_matches('-').to_string();
    if base.is_empty() { bail!("give your mod a name with letters or numbers") }
    let id = (1..).map(|n| if n == 1 { base.clone() } else { format!("{base}-{n}") }).find(|i| !root.join(i).exists()).unwrap();
    let d = dir(root, &id)?;
    fs::create_dir_all(&d)?;
    let mut info: serde_json::Value = serde_json::from_str(include_str!("../mod-template/mod.json"))?;
    info["name"] = name.trim().into();
    fs::write(d.join("mod.json"), serde_json::to_string_pretty(&info)?)?;
    fs::write(d.join("theme.css"), include_str!("../mod-template/theme.css"))?;
    fs::write(d.join("mod.js"), include_str!("../mod-template/mod.js"))?;
    fs::write(d.join("README.md"), include_str!("../mod-template/README.md"))?;
    Ok(id)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn template_makes_working_mods() {
        let root = std::env::temp_dir().join(format!("songjar-mods-{}", std::process::id()));
        assert_eq!(create(&root, " My First Mod! ").unwrap(), "my-first-mod");
        assert_eq!(create(&root, "My first mod").unwrap(), "my-first-mod-2");
        assert!(create(&root, "../").is_err());
        fs::create_dir_all(root.join("broken")).unwrap();
        let l = list(&root);
        assert_eq!(l.len(), 3);
        assert!(l[0].error.is_some() && l[1].error.is_none());
        assert!(code(&root, "my-first-mod").unwrap().js.contains("songjar."));
        assert!(code(&root, "../secret").is_err());
        fs::remove_dir_all(root).unwrap();
    }
}
