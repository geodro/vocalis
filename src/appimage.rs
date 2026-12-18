//! Whether this process is the Vocalis inside an AppImage, and which file that is.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// The AppImage this copy of Vocalis runs from, which, unlike its mount point,
/// stays put between launches.
pub fn running() -> Option<PathBuf> {
    from(std::env::var_os("APPIMAGE"), std::env::var_os("APPDIR"), std::env::current_exe().ok())
}

/// The runtime sets both variables, and every child inherits them: Vocalis
/// started from a terminal inside another AppImage sees that app's. Only an
/// executable inside the mounted `APPDIR` is really ours.
fn from(appimage: Option<OsString>, appdir: Option<OsString>, exe: Option<PathBuf>) -> Option<PathBuf> {
    let (appimage, appdir, exe) = (appimage?, appdir?, exe?);
    exe.starts_with(Path::new(&appdir)).then(|| PathBuf::from(appimage))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn our_own_appimage_is_found() {
        let found = from(
            Some("/home/me/Apps/Vocalis-x86_64.AppImage".into()),
            Some("/tmp/.mount_VocaliXYZ".into()),
            Some("/tmp/.mount_VocaliXYZ/usr/bin/vocalis".into()),
        );
        assert_eq!(found, Some("/home/me/Apps/Vocalis-x86_64.AppImage".into()));
    }

    #[test]
    fn another_apps_variables_are_not_ours() {
        let inherited = from(
            Some("/home/me/Apps/Editor.AppImage".into()),
            Some("/tmp/.mount_EditorABC".into()),
            Some("/usr/bin/vocalis".into()),
        );
        assert_eq!(inherited, None);
        assert_eq!(from(None, None, Some("/usr/bin/vocalis".into())), None);
    }
}
