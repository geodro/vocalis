//! "Start with the system" is just an XDG autostart entry. Keeping it a file on
//! disk means the switch can read its own state instead of guessing.

use std::io;
use std::path::PathBuf;

use crate::tray::APP_ID;

fn in_flatpak() -> bool {
    std::path::Path::new("/.flatpak-info").exists()
}

/// Inside the sandbox `XDG_CONFIG_HOME` points at the app's private config dir,
/// while the autostart directory the session actually reads is the host's one,
/// bind-mounted at its real path.
fn autostart_dir() -> Option<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    if in_flatpak() {
        return home.map(|h| h.join(".config").join("autostart"));
    }
    std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| home.map(|h| h.join(".config")))
        .map(|c| c.join("autostart"))
}

fn entry_path() -> Option<PathBuf> {
    autostart_dir().map(|d| d.join(format!("{APP_ID}.desktop")))
}

fn entry_contents() -> String {
    let exec = if in_flatpak() {
        format!("flatpak run {APP_ID} --hidden")
    } else {
        std::env::current_exe()
            .map(|p| format!("{} --hidden", p.display()))
            .unwrap_or_else(|_| "vocalis --hidden".into())
    };

    format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Name=Vocalis\n\
         Comment=Broadcast voice chain for your microphone\n\
         Exec={exec}\n\
         Icon={APP_ID}\n\
         Terminal=false\n\
         X-Flatpak={APP_ID}\n\
         X-GNOME-Autostart-enabled=true\n"
    )
}

pub fn is_enabled() -> bool {
    entry_path().is_some_and(|p| p.exists())
}

pub fn set(enabled: bool) -> io::Result<()> {
    let path = entry_path()
        .ok_or_else(|| io::Error::other("cannot locate the autostart directory"))?;

    if !enabled {
        return match std::fs::remove_file(&path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            other => other,
        };
    }

    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(&path, entry_contents())
}
