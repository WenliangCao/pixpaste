//! Updating the app from inside: looks for a newer release, downloads the patch to it (the
//! whole app when there is none that fits), and replaces the installed app.
//!
//! `nsh-updater` checks every step: the manifest against the public key in `nsh.json`, what
//! was downloaded against the manifest, and the new app's code signature.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use nsh_core::element::desktop::restart;
use nsh_core::platform::{HttpCache, HttpRequest};
use nsh_core::prelude::*;
use nsh_updater::install::Installation;
use nsh_updater::{Available, CONFIG_ASSET, Config, Delta, Download, delta};

/// The app's id in `nsh.json`: an installation of any other app is not this one.
const APP_ID: &str = "io.pixpaste.app";
/// Downloads come in pieces of this size, each one a step of the progress shown.
const PIECE: u64 = 512 * 1024;
/// Lets the app start before the first automatic check.
const FIRST_CHECK: Duration = Duration::from_secs(10);
const CHECK_EVERY: Duration = Duration::from_secs(24 * 60 * 60);

/// Where the app stands with a newer version.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateState {
    /// Not an installed release (a development run): there is nothing to replace.
    Unavailable,
    Idle,
    Checking,
    UpToDate,
    /// `installable` is false where the user cannot write, as on a disk image.
    Found {
        installable: bool,
    },
    Downloading {
        percent: u8,
    },
    /// Downloaded and checked; the app restarts into it when the user says so.
    Ready,
    Installing,
}

impl UpdateState {
    /// Whether a check may start: nothing is under way, and nothing is ready.
    fn may_check(&self) -> bool {
        matches!(self, Self::Idle | Self::UpToDate | Self::Found { .. })
    }
}

/// The newer version found, for people.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NewVersion {
    pub version: String,
    pub notes: String,
}

/// The update of the installed app. Its tasks belong to the app, not to the window that
/// started them.
#[derive(Clone, Copy)]
pub struct Updater {
    pub state: Signal<UpdateState>,
    pub new_version: Signal<NewVersion>,
    found: Signal<Option<Available>>,
    archive: Signal<Option<PathBuf>>,
    owner: Owner,
}

impl Updater {
    pub fn new() -> Self {
        let state = match installed() {
            Some(app) => {
                blocking(move || app.installation.remove_leftovers());
                UpdateState::Idle
            }
            None => UpdateState::Unavailable,
        };
        Self {
            state: signal(state),
            new_version: signal(NewVersion::default()),
            found: signal(None),
            archive: signal(None),
            owner: Owner::current(),
        }
    }

    /// Checks soon after the start and once a day, as long as `enabled` says so. A check
    /// that fails says nothing: the next one, or the user's own, will tell.
    pub fn check_daily(self, enabled: impl Fn() -> bool + 'static) {
        if self.state.get_untracked() == UpdateState::Unavailable {
            return;
        }
        self.owner.run(|| {
            spawn(async move {
                timer(FIRST_CHECK).await;
                loop {
                    if enabled()
                        && let Err(e) = self.look().await
                    {
                        log::warn!("automatic update check: {e}");
                    }
                    timer(CHECK_EVERY).await;
                }
            });
        });
    }

    /// The user's own check. `on_error` hears why it failed.
    pub fn check(self, on_error: impl Fn(String) + 'static) {
        self.owner.run(|| {
            spawn(async move {
                if let Err(e) = self.look().await {
                    on_error(e);
                }
            });
        });
    }

    /// Downloads the version found, ready to install.
    pub fn download(self, on_error: impl Fn(String) + 'static) {
        let Some(found) = self.found.get_untracked() else {
            return;
        };
        if self.state.get_untracked() != (UpdateState::Found { installable: true }) {
            return;
        }
        self.state.set(UpdateState::Downloading { percent: 0 });
        self.owner.run(|| {
            spawn(async move {
                let progress = move |percent| self.state.set(UpdateState::Downloading { percent });
                match fetch_update(&found, progress).await {
                    Ok(archive) => {
                        self.archive.set(Some(archive));
                        self.state.set(UpdateState::Ready);
                    }
                    Err(e) => {
                        self.state.set(UpdateState::Found { installable: true });
                        on_error(e);
                    }
                }
            });
        });
    }

    /// Replaces the app with the downloaded one and starts that. The app stays as it is
    /// when this fails.
    pub fn install_and_restart(self, on_error: impl Fn(String) + 'static) {
        let (Some(archive), Some(app)) = (self.archive.get_untracked(), installed()) else {
            return;
        };
        if self.state.get_untracked() != UpdateState::Ready {
            return;
        }
        self.state.set(UpdateState::Installing);
        self.owner.run(|| {
            spawn(async move {
                let work = move || {
                    let done = app.installation.install(&archive);
                    let _ = fs::remove_dir_all(download_dir());
                    done.map_err(|e| {
                        log::error!("{e}");
                        "无法替换当前应用".to_owned()
                    })
                };
                match run_blocking(work).await {
                    Ok(_) => restart(),
                    Err(e) => {
                        self.archive.set(None);
                        self.state.set(UpdateState::Found { installable: true });
                        on_error(e);
                    }
                }
            });
        });
    }

    async fn look(self) -> Result<(), String> {
        let before = self.state.get_untracked();
        if !before.may_check() {
            return Ok(());
        }
        let Some(app) = installed() else {
            return Ok(());
        };
        self.state.set(UpdateState::Checking);
        let answer = newer_version(&app).await;
        match answer {
            Ok(Some((found, installable))) => {
                self.new_version.set(NewVersion {
                    version: found.version.clone(),
                    notes: found.notes.clone().unwrap_or_default().trim().to_owned(),
                });
                self.found.set(Some(found));
                self.state.set(UpdateState::Found { installable });
                Ok(())
            }
            Ok(None) => {
                self.state.set(UpdateState::UpToDate);
                Ok(())
            }
            Err(e) => {
                self.state.set(before);
                Err(e)
            }
        }
    }
}

impl Default for Updater {
    fn default() -> Self {
        Self::new()
    }
}

/// The running app, when it is a release that `nsh package` made with an update source.
struct InstalledApp {
    config: Config,
    installation: Installation,
}

fn installed() -> Option<InstalledApp> {
    let executable = std::env::current_exe().ok()?;
    let resources = executable.parent()?.parent()?.join("Resources/nsh/assets");
    let bytes = fs::read(resources.join(CONFIG_ASSET)).ok()?;
    let installation = Installation::current(APP_ID, &bytes)?;
    let config = Config::parse(&bytes)
        .inspect_err(|e| log::error!("{e}"))
        .ok()?;
    Some(InstalledApp {
        config,
        installation,
    })
}

async fn newer_version(app: &InstalledApp) -> Result<Option<(Available, bool)>, String> {
    let manifest = get(&app.config.manifest_url()).await?;
    let signature = match app.config.signature_url() {
        Some(url) => Some(get(&url).await?),
        None => None,
    };
    let found = app
        .config
        .check(&manifest, signature.as_deref(), &nsh_updater::platform())
        .map_err(rejected)?;
    let installation = app.installation.clone();
    let installable = run_blocking(move || Ok(installation.can_install())).await?;
    Ok(found.map(|found| (found, installable)))
}

/// The new app's archive on disk, checked: made from the patch if it can be, else whole.
async fn fetch_update(found: &Available, progress: impl Fn(u8) + Copy) -> Result<PathBuf, String> {
    if let Some(patch) = &found.delta {
        match patched(patch, progress).await {
            Ok(archive) => return Ok(archive),
            Err(e) => log::warn!("downloading the whole app, the patch failed: {e}"),
        }
    }
    let (Some(sha256), Some(size)) = (found.sha256.clone(), found.size) else {
        return Err("没有适合这台 Mac 的版本".to_owned());
    };
    let archive = download(&found.url, size, progress).await?;
    run_blocking(move || {
        verify(&archive, &sha256)?;
        write_download("update.tar.gz", &archive)
    })
    .await
}

/// The new app made from the installed one and `patch`.
async fn patched(patch: &Delta, progress: impl Fn(u8)) -> Result<PathBuf, String> {
    let app = installed().ok_or("the app is not installed")?;
    let expected = patch.base.to_ascii_lowercase();
    let base = run_blocking(move || {
        let mut base = Vec::new();
        let sha256 = app
            .installation
            .delta_base(&mut base)
            .map_err(|e| e.to_string())?;
        if sha256 != expected {
            return Err("the installed app is not as it was released".to_owned());
        }
        Ok(base)
    })
    .await?;
    let bytes = download(&patch.url, patch.size, progress).await?;
    let (sha256, result) = (patch.sha256.clone(), patch.result.clone());
    run_blocking(move || {
        verify(&bytes, &sha256)?;
        let mut new = Vec::new();
        delta::apply(&base, bytes.as_slice(), &mut new, &result).map_err(|e| e.to_string())?;
        write_download("update.tar", &new)
    })
    .await
}

/// The `size` bytes at `url`, piece by piece. `progress` hears the percentage so far.
async fn download(url: &str, size: u64, progress: impl Fn(u8)) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    while (bytes.len() as u64) < size {
        let from = bytes.len() as u64;
        let to = (from + PIECE).min(size) - 1;
        let request = HttpRequest::get(url)
            .header("Range", format!("bytes={from}-{to}"))
            .cache(HttpCache::NoStore);
        let response = fetch(request).await?;
        match response.status() {
            206 if !response.body.is_empty() => bytes.extend(response.body),
            // The server does not do pieces and sent it all.
            200 => bytes = response.body,
            status => return Err(format!("服务器返回 {status}")),
        }
        if bytes.len() as u64 > size || (response.head.status == 200 && bytes.len() as u64 != size)
        {
            return Err("下载不完整".to_owned());
        }
        progress((bytes.len() as u64 * 100 / size) as u8);
    }
    Ok(bytes)
}

async fn get(url: &str) -> Result<Vec<u8>, String> {
    let response = fetch(HttpRequest::get(url).cache(HttpCache::NoStore)).await?;
    if response.ok() {
        Ok(response.body)
    } else {
        Err(format!("服务器返回 {}", response.status()))
    }
}

fn verify(bytes: &[u8], sha256: &str) -> Result<(), String> {
    let mut check = Download::new(sha256, Some(bytes.len() as u64));
    check.update(bytes).map_err(rejected)?;
    check.finish().map_err(rejected)
}

/// What the user hears of something that failed its check; the log has why.
fn rejected(e: nsh_updater::Error) -> String {
    log::error!("{e}");
    "更新文件没有通过校验".to_owned()
}

fn download_dir() -> PathBuf {
    std::env::temp_dir().join(format!("{APP_ID}.update"))
}

fn write_download(name: &str, bytes: &[u8]) -> Result<PathBuf, String> {
    let dir: &Path = &download_dir();
    fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let path = dir.join(name);
    fs::write(&path, bytes).map_err(|e| e.to_string())?;
    Ok(path)
}

async fn run_blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    blocking(work).await.map_err(|e| e.to_string())?
}
