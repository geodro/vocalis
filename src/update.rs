//! Updates for the builds nothing else updates: the Windows installer, the macOS
//! app and the AppImage. Flatpak installs are updated by Flatpak.
//!
//! A check is a single request to GitHub's "latest release". The download is
//! refused unless its SHA-256 matches the digest GitHub lists for that file.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[cfg(target_os = "macos")]
use anyhow::bail;
use anyhow::{ensure, Context, Result};
use serde::Deserialize;
use sha2::{Digest, Sha256};

const LATEST: &str = "https://api.github.com/repos/geodro/vocalis/releases/latest";
const RECHECK: Duration = Duration::from_secs(24 * 60 * 60);

#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    pub version: String,
    url: String,
    sha256: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub enum State {
    #[default]
    UpToDate,
    Available(Release),
    Installing(Release),
    /// Installed; the app should quit so the new version can start.
    Done,
    Failed(Release, String),
}

#[cfg(test)]
impl Release {
    /// A release whose download fails at once, for driving the UI.
    pub fn unreachable(version: &str) -> Self {
        Self { version: version.into(), url: "http://127.0.0.1:9/none".into(), sha256: String::new() }
    }
}

pub type Shared = Arc<Mutex<State>>;

/// The release file this copy of Vocalis was installed from, if it updates itself.
fn asset_name() -> Option<&'static str> {
    #[cfg(target_os = "windows")]
    return Some("vocalis-setup.exe");
    #[cfg(target_os = "macos")]
    return Some("Vocalis.dmg");
    // Flatpak, distro packages and `cargo build` all have their own way.
    #[cfg(target_os = "linux")]
    return crate::appimage::running().map(|_| "Vocalis-x86_64.AppImage");
}

/// Checks now and then once a day, for as long as the app runs.
pub fn watch() -> Shared {
    let state = Shared::default();
    let Some(asset) = asset_name() else { return state };
    let shared = state.clone();
    let _ = std::thread::Builder::new().name("vocalis-update".into()).spawn(move || loop {
        match check(asset) {
            Ok(Some(release)) => {
                if let Ok(mut state) = shared.lock() {
                    if *state == State::UpToDate {
                        *state = State::Available(release);
                    }
                }
            }
            Ok(None) => {}
            // Offline is the usual reason; tomorrow's check will do.
            Err(e) => eprintln!("vocalis: update check: {e:#}"),
        }
        std::thread::sleep(RECHECK);
    });
    state
}

/// Starts installing in the background; `state` ends at `Done` or `Failed`.
pub fn install(state: &Shared) {
    let release = match &*state.lock().unwrap() {
        State::Available(release) | State::Failed(release, _) => release.clone(),
        _ => return,
    };
    *state.lock().unwrap() = State::Installing(release.clone());
    let state = state.clone();
    let _ = std::thread::Builder::new().name("vocalis-install".into()).spawn(move || {
        let next = match download(&release).and_then(|file| apply(&file)) {
            Ok(()) => State::Done,
            Err(e) => State::Failed(release, format!("{e:#}")),
        };
        *state.lock().unwrap() = next;
    });
}

fn feed() -> String {
    // Lets a release be tried from a local server before it is published.
    std::env::var("VOCALIS_UPDATE_FEED").unwrap_or_else(|_| LATEST.into())
}

/// ring rather than rustls' default aws-lc, which needs CMake and a C
/// toolchain for every target, cross builds included.
#[allow(deprecated)] // the post-quantum suites come with aws-lc only
fn use_ring() {
    let _ = rustls::crypto::ring::default_provider().install_default();
}

fn check(asset: &str) -> Result<Option<Release>> {
    use_ring();
    let body = ureq::get(&feed())
        .header("User-Agent", "Vocalis")
        .header("Accept", "application/vnd.github+json")
        .call()?
        .body_mut()
        .read_to_string()?;
    pick(&body, env!("CARGO_PKG_VERSION"), asset)
}

#[derive(Deserialize)]
struct GithubRelease {
    tag_name: String,
    assets: Vec<GithubAsset>,
}

#[derive(Deserialize)]
struct GithubAsset {
    name: String,
    browser_download_url: String,
    digest: Option<String>,
}

/// The release to install, if the latest one is newer and carries our file.
fn pick(json: &str, current: &str, asset: &str) -> Result<Option<Release>> {
    let latest: GithubRelease = serde_json::from_str(json).context("unexpected reply from GitHub")?;
    let version = latest.tag_name.trim_start_matches('v').to_string();
    if !newer(&version, current) {
        return Ok(None);
    }
    // A release whose builds are still uploading lacks it for a few minutes.
    let Some(file) = latest.assets.into_iter().find(|a| a.name == asset) else { return Ok(None) };
    let sha256 = file
        .digest
        .and_then(|d| d.strip_prefix("sha256:").map(str::to_owned))
        .with_context(|| format!("{asset} in {version} has no checksum"))?;
    Ok(Some(Release { version, url: file.browser_download_url, sha256 }))
}

/// Compares dotted numbers; anything unparsable never counts as newer.
fn newer(candidate: &str, current: &str) -> bool {
    let parse = |v: &str| v.split('.').map(str::parse::<u64>).collect::<Result<Vec<_>, _>>().ok();
    match (parse(candidate), parse(current)) {
        (Some(candidate), Some(current)) => candidate > current,
        _ => false,
    }
}

fn download(release: &Release) -> Result<PathBuf> {
    let bytes = fetch(release)?;
    let path = staged_path(&staging_dir()?, &release.url);
    std::fs::write(&path, bytes).with_context(|| format!("cannot write {}", path.display()))?;
    Ok(path)
}

/// Hidden and suffixed: next to an AppImage under the release's own name it
/// would be written straight over the running one.
fn staged_path(dir: &Path, url: &str) -> PathBuf {
    let name = url.rsplit('/').next().unwrap_or("vocalis-update");
    dir.join(format!(".{name}.part"))
}

fn fetch(release: &Release) -> Result<Vec<u8>> {
    use_ring();
    let bytes = ureq::get(&release.url)
        .header("User-Agent", "Vocalis")
        .call()?
        .body_mut()
        .with_config()
        .limit(200 * 1024 * 1024)
        .read_to_vec()?;
    verify(&bytes, &release.sha256)?;
    Ok(bytes)
}

fn verify(bytes: &[u8], sha256: &str) -> Result<()> {
    let actual: String = Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect();
    ensure!(actual.eq_ignore_ascii_case(sha256), "the download is damaged or not the published file");
    Ok(())
}

/// Next to the AppImage, so putting the new one in place is a rename; elsewhere
/// the temporary directory.
fn staging_dir() -> Result<PathBuf> {
    #[cfg(target_os = "linux")]
    if let Some(appimage) = crate::appimage::running() {
        return appimage.parent().map(Path::to_path_buf).context("odd AppImage path");
    }
    Ok(std::env::temp_dir())
}

/// The installer closes the running app and starts the new one itself.
#[cfg(target_os = "windows")]
fn apply(installer: &Path) -> Result<()> {
    std::process::Command::new(installer)
        .args(["/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART"])
        .spawn()
        .context("cannot start the installer")?;
    Ok(())
}

#[cfg(target_os = "macos")]
fn apply(dmg: &Path) -> Result<()> {
    use std::process::Command;

    let exe = std::env::current_exe()?;
    // …/Vocalis.app/Contents/MacOS/vocalis
    let bundle = exe.ancestors().nth(3).filter(|b| b.extension().is_some_and(|e| e == "app"));
    let bundle = bundle.context("not running from an app bundle")?.to_path_buf();
    let mount = std::env::temp_dir().join("vocalis-update-mount");
    let run = |cmd: &mut Command| -> Result<()> {
        let status = cmd.status()?;
        ensure!(status.success(), "{cmd:?} failed");
        Ok(())
    };

    run(Command::new("hdiutil").args(["attach", "-nobrowse", "-readonly", "-mountpoint"]).arg(&mount).arg(dmg))?;
    let staged = bundle.with_extension("app.new");
    let _ = std::fs::remove_dir_all(&staged);
    let copied = run(Command::new("ditto").arg(mount.join("Vocalis.app")).arg(&staged));
    let _ = Command::new("hdiutil").arg("detach").arg(&mount).status();
    copied?;

    let old = bundle.with_extension("app.old");
    let _ = std::fs::remove_dir_all(&old);
    std::fs::rename(&bundle, &old).context("cannot replace the app; is it in a folder you can write to?")?;
    if let Err(e) = std::fs::rename(&staged, &bundle) {
        let _ = std::fs::rename(&old, &bundle);
        bail!("cannot put the new app in place: {e}");
    }
    let _ = std::fs::remove_dir_all(&old);
    relaunch_after_exit(std::process::id(), "open", &bundle)
}

#[cfg(target_os = "linux")]
fn apply(new: &Path) -> Result<()> {
    let appimage = crate::appimage::running().context("not an AppImage")?;
    replace_appimage(new, &appimage)?;
    relaunch_after_exit(std::process::id(), "", &appimage)
}

/// A rename, so a crash halfway never leaves a broken AppImage behind.
#[cfg(target_os = "linux")]
fn replace_appimage(new: &Path, appimage: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;

    std::fs::set_permissions(new, std::fs::Permissions::from_mode(0o755))?;
    std::fs::rename(new, appimage).with_context(|| format!("cannot replace {}", appimage.display()))
}

/// The new copy would find this one still running and only ask it to show its
/// window, so it waits until this process is gone.
#[cfg(unix)]
fn relaunch_after_exit(pid: u32, launcher: &str, target: &Path) -> Result<()> {
    let script = r#"while kill -0 "$1" 2>/dev/null; do sleep 0.2; done; shift; exec "$@""#;
    let mut cmd = std::process::Command::new("sh");
    cmd.args(["-c", script, "sh", &pid.to_string()]);
    if !launcher.is_empty() {
        cmd.arg(launcher);
    }
    cmd.arg(target).spawn().context("cannot schedule the restart")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn release_json(tag: &str, digest: Option<&str>) -> String {
        let digest = digest.map_or("null".into(), |d| format!("\"{d}\""));
        format!(
            r#"{{"tag_name":"{tag}","assets":[
                {{"name":"vocalis.flatpak","browser_download_url":"https://x/vocalis.flatpak","digest":"sha256:00"}},
                {{"name":"vocalis-setup.exe","browser_download_url":"https://x/vocalis-setup.exe","digest":{digest}}}]}}"#
        )
    }

    #[test]
    fn versions_compare_as_numbers() {
        assert!(newer("0.10.0", "0.9.9"));
        assert!(newer("1.0", "0.99.99"));
        assert!(!newer("0.1.1", "0.1.1"));
        assert!(!newer("0.1.0", "0.1.1"));
        assert!(!newer("0.2.0-beta", "0.1.1"));
    }

    #[test]
    fn a_newer_release_offers_our_own_file() {
        let release = pick(&release_json("v0.2.0", Some("sha256:ab12")), "0.1.1", "vocalis-setup.exe").unwrap();
        assert_eq!(
            release,
            Some(Release { version: "0.2.0".into(), url: "https://x/vocalis-setup.exe".into(), sha256: "ab12".into() })
        );
    }

    #[test]
    fn nothing_is_offered_when_up_to_date_or_still_uploading() {
        let json = release_json("v0.1.1", Some("sha256:ab12"));
        assert_eq!(pick(&json, "0.1.1", "vocalis-setup.exe").unwrap(), None);
        let json = release_json("v0.2.0", Some("sha256:ab12"));
        assert_eq!(pick(&json, "0.1.1", "Vocalis.dmg").unwrap(), None);
    }

    #[test]
    fn a_file_without_a_checksum_is_refused() {
        let json = release_json("v0.2.0", None);
        assert!(pick(&json, "0.1.1", "vocalis-setup.exe").is_err());
    }

    /// Serves `body` once over plain HTTP and returns its URL.
    fn serve_once(body: Vec<u8>) -> String {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/Vocalis-x86_64.AppImage", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let _ = stream.read(&mut [0; 4096]);
            let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
            stream.write_all(head.as_bytes()).unwrap();
            stream.write_all(&body).unwrap();
        });
        url
    }

    fn sha256_hex(bytes: &[u8]) -> String {
        Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
    }

    /// The whole Linux path but the click: download, check, swap the file, and
    /// start the new one once the old process is gone.
    #[cfg(target_os = "linux")]
    #[test]
    fn an_appimage_is_replaced_and_restarted() {
        let dir = std::env::temp_dir().join(format!("vocalis-update-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (appimage, started) = (dir.join("Vocalis-x86_64.AppImage"), dir.join("started"));
        std::fs::write(&appimage, "old").unwrap();
        let new = format!("#!/bin/sh\ntouch '{}'\n", started.display()).into_bytes();
        let release = Release { version: "9.9.9".into(), url: serve_once(new.clone()), sha256: sha256_hex(&new) };

        let staged = staged_path(&dir, &release.url);
        std::fs::write(&staged, fetch(&release).unwrap()).unwrap();
        assert_eq!(std::fs::read(&appimage).unwrap(), b"old", "staging touched the running AppImage");
        replace_appimage(&staged, &appimage).unwrap();
        let old_process = std::process::Command::new("sleep").arg("0.5").spawn().unwrap();
        relaunch_after_exit(old_process.id(), "", &appimage).unwrap();

        std::thread::sleep(Duration::from_millis(200));
        assert!(!started.exists(), "started before the old process was gone");
        let mut old_process = old_process;
        old_process.wait().unwrap();
        for _ in 0..30 {
            if started.exists() {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        assert!(started.exists(), "the new AppImage never started");
        assert_eq!(std::fs::read(&appimage).unwrap(), new);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_tampered_download_is_refused() {
        let release = Release {
            version: "9.9.9".into(),
            url: serve_once(b"evil".to_vec()),
            sha256: sha256_hex(b"good"),
        };
        assert!(fetch(&release).is_err());
    }

    #[test]
    fn a_damaged_download_is_refused() {
        let sha_of_abc = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        assert!(verify(b"abc", sha_of_abc).is_ok());
        assert!(verify(b"abd", sha_of_abc).is_err());
    }
}
