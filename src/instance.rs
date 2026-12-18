//! Keeps Vocalis to one running copy, so a second launch never publishes a second
//! virtual microphone. Plain files because that works the same on every desktop:
//! the OS drops the lock by itself if we crash.

use std::fs::{File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};

pub struct Instance {
    /// Holding the file open is what holds the lock.
    _lock: File,
    show_request: PathBuf,
}

fn show_request_path(dir: &Path) -> PathBuf {
    dir.join("show-window")
}

impl Instance {
    /// `None` means another copy is already running.
    pub fn claim(dir: &Path) -> io::Result<Option<Self>> {
        std::fs::create_dir_all(dir)?;
        let lock = OpenOptions::new().create(true).write(true).truncate(false).open(dir.join("instance.lock"))?;
        match lock.try_lock() {
            Ok(()) => {}
            Err(std::fs::TryLockError::WouldBlock) => return Ok(None),
            Err(std::fs::TryLockError::Error(e)) => return Err(e),
        }
        let instance = Self { _lock: lock, show_request: show_request_path(dir) };
        // Left over from a copy that died before answering it.
        instance.take_show_request();
        Ok(Some(instance))
    }

    /// True once for every time another launch asked for the window.
    pub fn take_show_request(&self) -> bool {
        std::fs::remove_file(&self.show_request).is_ok()
    }
}

/// Asks the copy that is already running to bring up its window.
pub fn request_show(dir: &Path) -> io::Result<()> {
    std::fs::write(show_request_path(dir), "")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("vocalis-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn second_launch_is_refused_until_the_first_exits() {
        let dir = scratch_dir("lock");
        let first = Instance::claim(&dir).unwrap();
        assert!(first.is_some());
        assert!(Instance::claim(&dir).unwrap().is_none());
        drop(first);
        assert!(Instance::claim(&dir).unwrap().is_some());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_show_request_is_answered_once() {
        let dir = scratch_dir("show");
        let first = Instance::claim(&dir).unwrap().unwrap();
        assert!(!first.take_show_request());
        request_show(&dir).unwrap();
        assert!(first.take_show_request());
        assert!(!first.take_show_request());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn an_unusable_directory_is_an_error() {
        let file = scratch_dir("not-a-dir");
        std::fs::write(&file, "").unwrap();
        assert!(Instance::claim(&file).is_err());
        std::fs::remove_file(file).unwrap();
    }
}
