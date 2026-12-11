//! The signed-in session: the token Fluxer gave at sign-in, kept in `session.json` beside the
//! settings (readable only by you, where the system allows that).

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Session {
    pub token: String,
    pub user_id: String,
}

fn path() -> Option<std::path::PathBuf> {
    crate::config::dir().map(|d| d.join("session.json"))
}

impl Session {
    pub fn load() -> Option<Session> {
        serde_json::from_str(&std::fs::read_to_string(path()?).ok()?).ok()
    }

    pub fn save(&self) -> Result<(), String> {
        let path = path().ok_or("no folder for settings on this system")?;
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        }
        let text = serde_json::to_string(self).map_err(|e| e.to_string())?;
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        use std::io::Write as _;
        options
            .open(&path)
            .and_then(|mut f| f.write_all(text.as_bytes()))
            .map_err(|e| format!("{}: {e}", path.display()))
    }

    /// Signs out here: forgets the token.
    pub fn forget() {
        if let Some(path) = path() {
            let _ = std::fs::remove_file(path);
        }
    }
}
