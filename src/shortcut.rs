//! The `tif` command: a short name for termiflux, made on request (first run, or Settings →
//! Client).

use std::path::{Path, PathBuf};

/// Makes `tif` start this program: beside it, if that folder can be written to (where the
/// program was put on the `PATH`), else in `~/.local/bin` (not on Windows). Returns where.
pub fn make() -> Result<PathBuf, String> {
    let exe = std::env::current_exe().and_then(|e| e.canonicalize()).map_err(|e| e.to_string())?;
    let beside = exe.parent().map(Path::to_path_buf);
    let home_bin = directories::BaseDirs::new().map(|b| b.home_dir().join(".local").join("bin"));
    let mut last = String::from("no folder to put it in");
    for dir in [beside, home_bin.filter(|_| cfg!(unix))].into_iter().flatten() {
        match make_in(&dir, &exe) {
            Ok(path) => return Ok(path),
            Err(e) => last = e,
        }
    }
    Err(last)
}

#[cfg(unix)]
fn make_in(dir: &Path, exe: &Path) -> Result<PathBuf, String> {
    let link = dir.join("tif");
    if let Ok(target) = std::fs::read_link(&link) {
        if target == exe {
            return Ok(link);
        }
        return Err(format!("{} is already something else", link.display()));
    }
    if link.exists() {
        return Err(format!("{} is already something else", link.display()));
    }
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    std::os::unix::fs::symlink(exe, &link).map_err(|e| format!("{}: {e}", link.display()))?;
    Ok(link)
}

#[cfg(windows)]
fn make_in(dir: &Path, exe: &Path) -> Result<PathBuf, String> {
    let script = dir.join("tif.cmd");
    let text = format!("@\"{}\" %*\r\n", exe.display());
    if script.exists() && std::fs::read_to_string(&script).ok().as_deref() != Some(text.as_str()) {
        return Err(format!("{} is already something else", script.display()));
    }
    std::fs::write(&script, text).map_err(|e| format!("{}: {e}", script.display()))?;
    Ok(script)
}

/// Whether `path`'s folder is on the `PATH` (so the command works by its name).
pub fn on_path(path: &Path) -> bool {
    let Some(dir) = path.parent() else { return false };
    std::env::var_os("PATH").is_some_and(|p| {
        std::env::split_paths(&p).any(|d| d.canonicalize().ok().as_deref() == dir.canonicalize().ok().as_deref())
    })
}

/// Takes the shortcut away again (only if it is ours).
pub fn remove(path: &Path) -> Result<(), String> {
    #[cfg(unix)]
    let ours = std::fs::read_link(path).is_ok();
    #[cfg(windows)]
    let ours = path.extension().is_some_and(|e| e == "cmd");
    if !ours {
        return Err(format!("{} isn't the shortcut termiflux made", path.display()));
    }
    std::fs::remove_file(path).map_err(|e| format!("{}: {e}", path.display()))
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn the_shortcut_points_at_the_program_and_is_not_made_over_something_else() {
        let dir = std::env::temp_dir().join(format!("termiflux-shortcut-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("termiflux");
        std::fs::write(&exe, "").unwrap();
        let link = make_in(&dir, &exe).unwrap();
        assert_eq!(std::fs::read_link(&link).unwrap(), exe);
        assert_eq!(make_in(&dir, &exe).unwrap(), link, "making it again is fine");
        let other = dir.join("other");
        std::fs::write(&other, "").unwrap();
        assert!(make_in(&dir, &other).is_err(), "never replaces a different tif");
        remove(&link).unwrap();
        assert!(!link.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
