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

use super::Manual;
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

/// Desktops known to start what was registered with them.
const HANDLES_AUTOSTART: [&str; 12] = [
    "gnome", "kde", "xfce", "x-cinnamon", "cinnamon", "mate", "lxqt", "lxde", "budgie", "pantheon", "unity",
    "cosmic",
];

fn current_desktop() -> String {
    std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default()
}

/// The variable can list several names, such as "ubuntu:GNOME".
fn handles_autostart(desktop: &str) -> bool {
    desktop.split(':').any(|name| HANDLES_AUTOSTART.contains(&name.to_lowercase().as_str()))
}

/// Returns the state that is actually in effect, which is not always the one
/// asked for: the portal may hand the request to the user and come back with no.
pub async fn set(enabled: bool) -> Result<bool> {
    // Elsewhere, registering may well do nothing, and there is no way to check.
    // Better to stay off and have `manual_setup` explain.
    if enabled && !handles_autostart(&current_desktop()) {
        return Ok(false);
    }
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

/// `granted` is whether switching startup on seemed to work.
pub fn manual_setup(granted: bool) -> Option<Manual> {
    let command = if in_flatpak() {
        format!("flatpak run {APP_ID} --hidden")
    } else {
        shell_quoted(&launch_command())
    };
    manual_for(&current_desktop(), &command, granted)
}

/// A startup file hands the line to a shell, which would split a path with
/// spaces in it.
fn shell_quoted(command: &str) -> String {
    let Some(program) = command.strip_suffix(" --hidden") else { return command.into() };
    if !program.contains(|c: char| c.is_whitespace() || "'\"()&;$`".contains(c)) {
        return command.into();
    }
    format!("'{}' --hidden", program.replace('\'', r"'\''"))
}

/// Anything but a known desktop gets the instructions, window managers never
/// heard of included. The common ones also get their file and syntax.
fn manual_for(desktop: &str, command: &str, granted: bool) -> Option<Manual> {
    let window_manager = desktop.split(':').find_map(|name| match name.to_lowercase().as_str() {
        "sway" => Some(("~/.config/sway/config", "exec ")),
        "i3" => Some(("~/.config/i3/config", "exec ")),
        "hyprland" => Some(("~/.config/hypr/hyprland.conf", "exec-once = ")),
        _ => None,
    });

    let unchecked = "Vocalis cannot set this up here, or check that it was done, so the switch stays off.";
    let (reason, place, prefix) = match window_manager {
        Some((place, prefix)) => (unchecked, place, prefix),
        None if !handles_autostart(desktop) => (unchecked, "your window manager\u{2019}s startup file", ""),
        None if granted => return None,
        None => ("Your desktop did not let Vocalis set this up.", "your desktop\u{2019}s startup programs", ""),
    };

    Some(Manual { reason: reason.into(), place, line: format!("{prefix}{command}") })
}

#[cfg(test)]
mod tests {
    use super::*;

    const COMMAND: &str = "vocalis --hidden";

    #[test]
    fn a_path_with_spaces_stays_one_word() {
        assert_eq!(shell_quoted("/opt/vocalis --hidden"), "/opt/vocalis --hidden");
        assert_eq!(shell_quoted("/my apps/vocalis --hidden"), "'/my apps/vocalis' --hidden");
    }

    #[test]
    fn sway_gets_a_line_for_its_config() {
        let manual = manual_for("sway:wlroots", COMMAND, false).unwrap();
        assert_eq!(manual.line, "exec vocalis --hidden");
        assert_eq!(manual.place, "~/.config/sway/config");
    }

    #[test]
    fn an_unknown_window_manager_gets_the_command_too() {
        for desktop in ["niri", "dwm", ""] {
            assert!(!handles_autostart(desktop), "{desktop:?}");
            assert_eq!(manual_for(desktop, COMMAND, false).unwrap().line, COMMAND);
        }
    }

    #[test]
    fn a_known_desktop_needs_help_only_when_it_refused() {
        assert_eq!(manual_for("ubuntu:GNOME", COMMAND, true), None);
        assert_eq!(manual_for("KDE", COMMAND, false).unwrap().line, COMMAND);
    }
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

/// An AppImage runs from a mount point that changes on every launch.
fn launch_command() -> String {
    if let Some(appimage) = crate::appimage::running() {
        return format!("{} --hidden", appimage.display());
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

