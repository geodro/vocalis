//! The per-user Run key on Windows, a LaunchAgent on macOS.

use anyhow::{Context, Result};
use auto_launch::{AutoLaunch, AutoLaunchBuilder};

fn entry() -> Result<AutoLaunch> {
    let exe = std::env::current_exe()?;
    let path = exe.to_str().context("the path to Vocalis is not valid Unicode")?;
    Ok(AutoLaunchBuilder::new()
        .set_app_name("Vocalis")
        .set_app_path(path)
        .set_args(&["--hidden"])
        .build()?)
}

pub fn is_enabled() -> bool {
    entry().is_ok_and(|entry| entry.is_enabled().unwrap_or(false))
}

/// Returns the state that is actually in effect. Async only to match Linux, where
/// the desktop may stop to ask the user.
pub async fn set(enabled: bool) -> Result<bool> {
    let entry = entry()?;
    if enabled { entry.enable()? } else { entry.disable()? }
    Ok(entry.is_enabled()?)
}

/// Windows and macOS always honour their own entry.
pub fn manual_setup(_granted: bool) -> Option<super::Manual> {
    None
}
