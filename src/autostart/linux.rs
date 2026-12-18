//! "Start with the system".
//!
//! Outside the sandbox this is an XDG autostart entry we write ourselves. Inside
//! it, that entry lives on the host and only the Background portal is allowed to
//! write it — Flathub rejects an app that reaches into `~/.config/autostart` on
//! its own. The portal has no call to read the entry back, so we keep our own
//! marker next to the config to know where the switch should sit at launch.

use std::io;
use std::path::PathBuf;

use anyhow::Result;

use crate::tray::APP_ID;

fn in_flatpak() -> bool {
    std::path::Path::new("/.flatpak-info").exists()
}

fn config_home() -> Option<PathBuf> {
    std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
}

fn entry_path() -> Option<PathBuf> {
    config_home().map(|c| c.join("autostart").join(format!("{APP_ID}.desktop")))
}

fn marker_path() -> Option<PathBuf> {
    config_home().map(|c| c.join("vocalis").join("autostart"))
}

pub fn is_enabled() -> bool {
    let path = if in_flatpak() { marker_path() } else { entry_path() };
    path.is_some_and(|p| p.exists())
}

/// Returns the state that is actually in effect, which is not always the one
/// asked for: the portal may hand the request to the user and come back with no.
pub async fn set(enabled: bool) -> Result<bool> {
    if !in_flatpak() {
        write_entry(enabled)?;
        return Ok(enabled);
    }

    let granted = ashpd::desktop::background::Background::request()
        .reason("Vocalis starts hidden in the tray so your processed microphone is ready at login")
        .auto_start(enabled)
        .command(&["vocalis", "--hidden"])
        .dbus_activatable(false)
        .send()
        .await?
        .response()?
        .auto_start();

    write_marker(granted)?;
    Ok(granted)
}

fn write_marker(enabled: bool) -> io::Result<()> {
    let path = marker_path().ok_or_else(|| io::Error::other("cannot locate the config directory"))?;
    if !enabled {
        return remove(&path);
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(&path, "")
}

fn write_entry(enabled: bool) -> io::Result<()> {
    let path = entry_path().ok_or_else(|| io::Error::other("cannot locate the autostart directory"))?;
    if !enabled {
        return remove(&path);
    }

    let exec = launch_command();

    let contents = format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Name=Vocalis\n\
         Comment=Broadcast voice chain for your microphone\n\
         Exec={exec}\n\
         Icon={APP_ID}\n\
         Terminal=false\n\
         X-GNOME-Autostart-enabled=true\n"
    );

    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(&path, contents)
}

/// An AppImage runs from a mount point that changes on every launch; its runtime
/// sets `APPIMAGE` to the file that stays put.
fn launch_command() -> String {
    if let Some(appimage) = std::env::var_os("APPIMAGE") {
        return format!("{} --hidden", PathBuf::from(appimage).display());
    }
    std::env::current_exe()
        .map(|p| format!("{} --hidden", p.display()))
        .unwrap_or_else(|_| "vocalis --hidden".into())
}

fn remove(path: &PathBuf) -> io::Result<()> {
    match std::fs::remove_file(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_appimage_starts_from_its_file_not_its_mount() {
        // SAFETY: no other test reads or writes this variable.
        unsafe { std::env::set_var("APPIMAGE", "/home/me/Apps/Vocalis.AppImage") };
        assert_eq!(launch_command(), "/home/me/Apps/Vocalis.AppImage --hidden");
    }
}
