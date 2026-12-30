//! "Start with the system".

/// How to set up startup by hand, where Vocalis cannot do it alone.
#[derive(Clone, Debug, PartialEq)]
pub struct Manual {
    /// Why the switch was not enough.
    pub reason: String,
    /// Where the line goes.
    pub place: &'static str,
    pub line: String,
}

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
pub use linux::{is_enabled, manual_setup, set};

#[cfg(not(target_os = "linux"))]
mod native;
#[cfg(not(target_os = "linux"))]
pub use native::{is_enabled, manual_setup, set};
