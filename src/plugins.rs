//! extuxer plugins in termiflux: kept in the `plugins` folder beside the settings, turned on
//! and off in Settings → Extuxer, sent Fluxer's events, and asked how to decorate names.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use extuxer_host::{Action, Manifest, Plugin};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// Where to find more plugins (Settings → Extuxer → Browse).
pub const CATALOG: &str = "https://api.github.com/repos/Zexolver/extuxer-plugins/releases/latest";

/// What termiflux keeps about a plugin (in `plugins/state.json`).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Saved {
    pub enabled: bool,
    /// Permissions you allowed.
    pub granted: Vec<String>,
    pub settings: HashMap<String, Value>,
    pub store: HashMap<String, Value>,
}

/// One installed plugin: its manifest, and the running plugin when it is on.
pub struct Installed {
    pub manifest: Manifest,
    pub file: PathBuf,
    pub saved: Saved,
    pub running: Option<Plugin>,
    /// Why it couldn't start, or stopped.
    pub trouble: Option<String>,
}

/// A piece of text a plugin puts by a name.
#[derive(Clone, Debug, PartialEq)]
pub struct Mark {
    pub text: String,
    pub color: Option<(u8, u8, u8)>,
}

#[derive(Default)]
pub struct Plugins {
    pub list: Vec<Installed>,
    dir: Option<PathBuf>,
    /// Decorations given: (user, context) → marks after the name. Cleared when something
    /// they may depend on changes.
    marks: HashMap<(String, &'static str), Vec<Mark>>,
    /// Messages plugins asked to send (they had the permission): (channel, text).
    pub outbox: Vec<(String, String)>,
    /// Lines plugins logged, for the log file.
    pub log: Vec<String>,
}

fn host_info() -> Value {
    json!({ "name": "termiflux", "version": env!("CARGO_PKG_VERSION"), "api": extuxer_host::API, "draws": ["text", "color"] })
}

impl Plugins {
    /// The plugins in `dir` (the config folder's `plugins`), the ones that are on started.
    pub fn load(config_dir: Option<&Path>) -> Plugins {
        let dir = config_dir.map(|d| d.join("plugins"));
        let mut plugins = Plugins { dir: dir.clone(), ..Plugins::default() };
        let Some(dir) = dir else { return plugins };
        let saved: HashMap<String, Saved> = std::fs::read_to_string(dir.join("state.json"))
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default();
        let mut files: Vec<PathBuf> = std::fs::read_dir(&dir)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|e| e == "wasm"))
            .collect();
        files.sort();
        for file in files {
            let Ok(bytes) = std::fs::read(&file) else { continue };
            let Ok(manifest) = Manifest::read(&bytes) else { continue };
            let saved = saved.get(&manifest.id).cloned().unwrap_or_default();
            let mut installed = Installed { manifest, file, saved, running: None, trouble: None };
            if installed.saved.enabled {
                start(&mut installed, &bytes);
            }
            plugins.list.push(installed);
        }
        plugins
    }

    fn save(&self) {
        let Some(dir) = &self.dir else { return };
        let state: HashMap<&String, &Saved> = self.list.iter().map(|p| (&p.manifest.id, &p.saved)).collect();
        if let Ok(text) = serde_json::to_string_pretty(&state) {
            let _ = std::fs::create_dir_all(dir);
            let _ = std::fs::write(dir.join("state.json"), text);
        }
    }

    /// Adds a plugin from its bytes (a file read, or a download); its id if it worked. It
    /// stays off until turned on.
    pub fn install(&mut self, bytes: &[u8]) -> Result<String, String> {
        let manifest = Manifest::read(bytes)?;
        let dir = self.dir.clone().ok_or("no folder for settings on this system")?;
        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let file = dir.join(format!("{}.wasm", manifest.id));
        std::fs::write(&file, bytes).map_err(|e| format!("{}: {e}", file.display()))?;
        let id = manifest.id.clone();
        // A newer copy of one installed: it replaces it, keeping its settings.
        let saved = match self.list.iter().position(|p| p.manifest.id == id) {
            Some(at) => self.list.remove(at).saved,
            None => Saved::default(),
        };
        let mut installed = Installed { manifest, file, saved, running: None, trouble: None };
        if installed.saved.enabled {
            start(&mut installed, bytes);
        }
        self.list.push(installed);
        self.list.sort_by_key(|p| p.manifest.name.to_lowercase());
        self.save();
        self.marks.clear();
        Ok(id)
    }

    pub fn remove(&mut self, at: usize) {
        if at < self.list.len() {
            let gone = self.list.remove(at);
            let _ = std::fs::remove_file(&gone.file);
            self.save();
            self.marks.clear();
        }
    }

    /// Permissions plugin `at` asks for that you haven't allowed yet.
    pub fn missing_permissions(&self, at: usize) -> Vec<String> {
        self.list.get(at).map_or_else(Vec::new, |p| {
            p.manifest.permissions.iter().filter(|perm| !p.saved.granted.contains(perm)).cloned().collect()
        })
    }

    /// Turns plugin `at` on (allowing its permissions) or off.
    pub fn set_enabled(&mut self, at: usize, on: bool) {
        let Some(p) = self.list.get_mut(at) else { return };
        p.saved.enabled = on;
        if on {
            p.saved.granted = p.manifest.permissions.clone();
            match std::fs::read(&p.file) {
                Ok(bytes) => start(p, &bytes),
                Err(e) => p.trouble = Some(e.to_string()),
            }
        } else {
            p.running = None;
            p.trouble = None;
        }
        self.save();
        self.marks.clear();
    }

    /// A plugin's setting, as set (or its default).
    pub fn setting(&self, at: usize, key: &str) -> Value {
        self.list
            .get(at)
            .map_or(Value::Null, |p| p.saved.settings.get(key).cloned().unwrap_or_else(|| p.manifest.default_of(key)))
    }

    pub fn set_setting(&mut self, at: usize, key: &str, value: Value) {
        let Some(p) = self.list.get_mut(at) else { return };
        p.saved.settings.insert(key.to_owned(), value.clone());
        if let Some(running) = &mut p.running {
            running.set_setting(key, value);
        }
        self.save();
        self.marks.clear();
    }

    /// Sends an event to every plugin running that wants it.
    pub fn event(&mut self, name: &str, data: &Value) {
        if !self.list.iter().any(|p| p.running.as_ref().is_some_and(|r| r.wants(name))) {
            return;
        }
        for p in &mut self.list {
            if let Some(running) = &mut p.running {
                running.event(name, data.clone());
            }
        }
        if matches!(name, "ready" | "presence_update") {
            self.marks.clear();
        }
        self.collect();
    }

    /// What plugins asked for since (messages to send, log lines); stopped ones noted.
    fn collect(&mut self) {
        let mut changed = false;
        for p in &mut self.list {
            let Some(running) = &mut p.running else { continue };
            for action in running.take_actions() {
                match action {
                    Action::SendMessage { channel_id, content } => self.outbox.push((channel_id, content)),
                    Action::Log { level, line } => self.log.push(format!("[{}:{level}] {line}", p.manifest.id)),
                }
            }
            if let Some(store) = running.take_store() {
                p.saved.store = store;
                changed = true;
            }
            if let Some(why) = running.stopped.clone() {
                p.trouble = Some(format!("stopped: {why}"));
                p.running = None;
            }
        }
        if changed {
            self.save();
        }
    }

    /// The marks plugins put after `user`'s name in `context` (`message`, `member_list`,
    /// `dm_list`, `profile`).
    pub fn marks(&mut self, user: &str, context: &'static str) -> Vec<Mark> {
        if !self.list.iter().any(|p| p.running.as_ref().is_some_and(|r| r.wants("decorate_name"))) {
            return Vec::new();
        }
        let key = (user.to_owned(), context);
        if let Some(known) = self.marks.get(&key) {
            return known.clone();
        }
        let mut marks = Vec::new();
        for p in &mut self.list {
            let Some(running) = &mut p.running else { continue };
            let Some(answer) = running.event("decorate_name", json!({ "user_id": user, "context": context })) else {
                continue;
            };
            for m in answer.get("after").and_then(Value::as_array).into_iter().flatten() {
                if let Some(text) = m.get("text").and_then(Value::as_str).filter(|t| !t.is_empty()) {
                    let color = m.get("color").and_then(Value::as_str).and_then(hex_color);
                    marks.push(Mark { text: text.chars().take(16).collect(), color });
                }
            }
        }
        self.collect();
        self.marks.insert(key, marks.clone());
        marks
    }
}

fn start(p: &mut Installed, bytes: &[u8]) {
    let granted: HashSet<String> = p.saved.granted.iter().cloned().collect();
    match Plugin::load(bytes, p.saved.settings.clone(), p.saved.store.clone(), granted, host_info()) {
        Ok(running) => {
            p.running = Some(running);
            p.trouble = None;
        }
        Err(e) => {
            p.running = None;
            p.trouble = Some(e);
        }
    }
}

fn hex_color(text: &str) -> Option<(u8, u8, u8)> {
    let hex = text.strip_prefix('#')?;
    if hex.len() != 6 {
        return None;
    }
    let n = u32::from_str_radix(hex, 16).ok()?;
    Some(((n >> 16) as u8, (n >> 8) as u8, n as u8))
}

/// A presence as plugins see it.
pub fn presence(user: &str, status: &str, mobile: bool) -> Value {
    json!({ "user_id": user, "status": status, "mobile": mobile })
}

/// Fetches a plugin from a link (at most 20 MB).
pub fn download(url: &str) -> Result<Vec<u8>, String> {
    let agent = ureq::Agent::config_builder()
        .user_agent(concat!("termiflux/", env!("CARGO_PKG_VERSION")))
        .timeout_global(Some(std::time::Duration::from_secs(60)))
        .build()
        .new_agent();
    let mut answer = agent.get(url).call().map_err(|e| e.to_string())?;
    answer.body_mut().with_config().limit(20 * 1024 * 1024).read_to_vec().map_err(|e| e.to_string())
}

/// The plugins in extuxer-plugins' latest release: (file name, link).
pub fn catalog() -> Result<Vec<(String, String)>, String> {
    let bytes = download(CATALOG)?;
    let release: Value = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    Ok(release["assets"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|a| Some((a["name"].as_str()?.to_owned(), a["browser_download_url"].as_str()?.to_owned())))
        .filter(|(name, _)| name.ends_with(".wasm"))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_come_from_hex() {
        assert_eq!(hex_color("#3ba55c"), Some((0x3b, 0xa5, 0x5c)));
        assert_eq!(hex_color("green"), None);
    }

    #[test]
    fn an_empty_folder_has_no_plugins_and_bad_files_are_refused() {
        let dir = std::env::temp_dir().join(format!("termiflux-plugins-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut plugins = Plugins::load(Some(&dir));
        assert!(plugins.list.is_empty());
        assert!(plugins.install(b"not a plugin").is_err());
        assert!(plugins.marks("1", "message").is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
