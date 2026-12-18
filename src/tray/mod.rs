//! The tray icon. It only flips atomics; the loop in `main` picks the changes up
//! on the UI thread.

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
pub use linux::spawn;

#[cfg(not(target_os = "linux"))]
mod native;
#[cfg(not(target_os = "linux"))]
pub use native::spawn;

use std::sync::atomic::{AtomicBool, Ordering};

pub const APP_ID: &str = "co.dumitres.Vocalis";

/// Set by the tray, consumed by the loop in `main`.
#[derive(Debug, Default)]
pub struct Requests {
    pub show: AtomicBool,
    pub quit: AtomicBool,
}

impl Requests {
    pub fn take_show(&self) -> bool {
        self.show.swap(false, Ordering::Relaxed)
    }
    pub fn take_quit(&self) -> bool {
        self.quit.swap(false, Ordering::Relaxed)
    }
}
