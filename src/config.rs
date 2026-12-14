//! Settings, kept in `config.toml` in the platform's config folder (or `$TERMIFLUX_CONFIG_DIR`).

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

/// How pictures in messages (images, avatars) are shown.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Pictures {
    /// Not at all: a message with a picture shows its link.
    #[default]
    Off,
    /// As coloured characters (works in every terminal).
    Ascii,
    /// With half-block characters, two pixels a cell (works in every terminal).
    Halfblocks,
    /// With the terminal's own graphics (kitty, sixel or iTerm2), where it has them.
    Graphics,
}

/// How animated pictures (GIFs) are shown, when pictures are.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Gifs {
    /// Not at all: the message shows its link.
    #[default]
    Off,
    /// Their first frame, standing still.
    Still,
    /// Moving.
    Animated,
}

/// The settings about this client itself (Settings → Client).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Client {
    pub pictures: Pictures,
    pub gifs: Gifs,
    /// Where the `tif` shortcut was made, if it was.
    pub shortcut: Option<PathBuf>,
    /// Times as 14:05 rather than 2:05 PM.
    #[serde(default = "yes")]
    pub clock_24h: bool,
    /// Show who is typing.
    #[serde(default = "yes")]
    pub typing: bool,
    /// Ring the terminal's bell on a ping (in a conversation not open).
    pub bell: bool,
}

fn yes() -> bool {
    true
}

impl Default for Client {
    fn default() -> Client {
        Client { pictures: Pictures::Off, gifs: Gifs::Off, shortcut: None, clock_24h: true, typing: true, bell: false }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// The first-run questions have been answered.
    pub set_up: bool,
    pub client: Client,
}

/// The folder settings live in.
pub fn dir() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("TERMIFLUX_CONFIG_DIR").filter(|d| !d.is_empty()) {
        return Some(PathBuf::from(dir));
    }
    directories::ProjectDirs::from("", "", "termiflux").map(|p| p.config_dir().to_path_buf())
}

impl Config {
    /// The saved settings, or the defaults (first run) if there are none.
    pub fn load() -> Result<Config, String> {
        let Some(path) = dir().map(|d| d.join("config.toml")) else { return Ok(Config::default()) };
        match std::fs::read_to_string(&path) {
            Ok(text) => toml::from_str(&text).map_err(|e| format!("{}: {e}", path.display())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Config::default()),
            Err(e) => Err(format!("{}: {e}", path.display())),
        }
    }

    pub fn save(&self) -> Result<(), String> {
        let dir = dir().ok_or("no folder for settings on this system")?;
        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let text = toml::to_string_pretty(self).map_err(|e| e.to_string())?;
        // Written whole, then put in place: a crash mid-write doesn't lose the settings.
        let (path, temp) = (dir.join("config.toml"), dir.join("config.toml.new"));
        std::fs::write(&temp, text).map_err(|e| format!("{}: {e}", temp.display()))?;
        std::fs::rename(&temp, &path).map_err(|e| format!("{}: {e}", path.display()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_read_back_as_saved_and_missing_ones_take_defaults() {
        let config = Config {
            set_up: true,
            client: Client { pictures: Pictures::Halfblocks, gifs: Gifs::Still, ..Client::default() },
        };
        let text = toml::to_string_pretty(&config).unwrap();
        assert!(text.contains("pictures = \"halfblocks\""), "{text}");
        assert_eq!(toml::from_str::<Config>(&text).unwrap(), config);
        // An older file without some settings still loads.
        let old: Config = toml::from_str("set_up = true\n[client]\ngifs = \"animated\"\n").unwrap();
        assert_eq!(old.client.pictures, Pictures::Off);
        assert_eq!(old.client.gifs, Gifs::Animated);
    }
}
