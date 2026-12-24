//! Start at login through a per-user LaunchAgent.

use std::path::PathBuf;
use std::{env, fs, io};

use crate::text::{is_translocated, launch_agent_plist};

const LABEL: &str = "io.github.bodman.langflip";

/// Creates or removes the LaunchAgent. It takes effect at the next login.
pub fn sync_auto_start(enabled: bool) -> Result<(), String> {
    let home = env::var_os("HOME").ok_or("HOME is not set")?;
    let dir = PathBuf::from(home).join("Library/LaunchAgents");
    let path = dir.join(format!("{LABEL}.plist"));

    if !enabled {
        return match fs::remove_file(&path) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => {
                Err(format!("failed to remove {}: {e}", path.display()))
            }
            _ => Ok(()),
        };
    }

    let exe =
        env::current_exe().map_err(|e| format!("failed to locate the current executable: {e}"))?;
    let exe = exe.to_str().ok_or("the executable path is not UTF-8")?;
    if is_translocated(exe) {
        return Err("move LangFlip to the Applications folder to start it at login".into());
    }

    // Rewriting an unchanged file would make macOS announce a new background item.
    let plist = launch_agent_plist(LABEL, exe);
    if fs::read_to_string(&path).is_ok_and(|current| current == plist) {
        return Ok(());
    }
    fs::create_dir_all(&dir)
        .and_then(|()| fs::write(&path, plist))
        .map_err(|e| format!("failed to write {}: {e}", path.display()))
}
