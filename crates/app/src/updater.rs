//! GitHub Releases update checker and self-updater powered by `gpui-updater-core`.

use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use gpui_updater_core::{
    BundleVersion, CancelToken, CodeSigning, EngineConfig, Error as UpdaterError, Ownership,
    OwnershipHints, Release, UpdateEngine, UpdateSource, Verification, Version,
};
use herdr_prefs::Store as PrefsStore;
use herdr_ui_views::state::{AppUpdateState, AppUpdateStatus, UpdateReleaseInfo};
use serde::Deserialize;
use tokio::sync::mpsc;
use tracing::{info, warn};
use ureq::Agent;
use ureq::tls::{RootCerts, TlsConfig};

pub const DEFAULT_REPO: &str = "Maidang1/hergo";
const DEFAULT_API_BASE: &str = "https://api.github.com";

const INITIAL_CHECK_DELAY: Duration = Duration::from_secs(8);
const CHECK_INTERVAL: Duration = Duration::from_secs(24 * 60 * 60);
const RETRY_INTERVAL: Duration = Duration::from_secs(60 * 60);

const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
const RESPONSE_TIMEOUT: Duration = Duration::from_secs(30);
const MAX_CHECKSUM_BYTES: u64 = 1024 * 1024;
const PROGRESS_THROTTLE: Duration = Duration::from_millis(100);
const USER_AGENT: &str = concat!("herdr-ui/", env!("CARGO_PKG_VERSION"));

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct GhAsset {
    pub name: String,
    pub browser_download_url: String,
    #[serde(default)]
    pub size: u64,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct GhRelease {
    pub tag_name: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub body: Option<String>,
    #[serde(default)]
    pub draft: bool,
    #[serde(default)]
    pub prerelease: bool,
    #[serde(default)]
    pub html_url: Option<String>,
    #[serde(default)]
    pub published_at: Option<String>,
    #[serde(default)]
    pub assets: Vec<GhAsset>,
}

#[derive(Debug, Clone)]
struct ReleaseMeta {
    tag_name: String,
    published_date: Option<String>,
    has_platform_asset: bool,
}

/// Custom [`UpdateSource`] reading GitHub Releases for `Maidang1/hergo`.
///
/// Handles both `v*` and `rust-v*` tags, platform-prefixed checksum assets
/// (`Herdr-UI-<ver>-macos-arm64-SHA256SUMS` or `SHA256SUMS`), and releases
/// where no installable asset exists for the running platform so the UI can
/// still direct the user to the GitHub Release page.
#[derive(Clone)]
pub(crate) struct HergoGitHubSource {
    owner: String,
    repo: String,
    api_base: String,
    token: Option<String>,
    os: &'static str,
    arch: &'static str,
    last_meta: Arc<Mutex<Option<ReleaseMeta>>>,
}

impl HergoGitHubSource {
    pub(crate) fn new(owner: impl Into<String>, repo: impl Into<String>) -> Self {
        Self {
            owner: owner.into(),
            repo: repo.into(),
            api_base: DEFAULT_API_BASE.to_owned(),
            token: None,
            os: std::env::consts::OS,
            arch: std::env::consts::ARCH,
            last_meta: Arc::new(Mutex::new(None)),
        }
    }

    pub(crate) fn from_env() -> Self {
        let (owner, repo) = parse_repo_slug(
            std::env::var("HERGO_UPDATE_REPO").ok().as_deref(),
            DEFAULT_REPO,
        );
        let api_base = std::env::var("HERGO_UPDATE_API_BASE")
            .ok()
            .map(|s| s.trim().trim_end_matches('/').to_owned())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| DEFAULT_API_BASE.to_owned());
        let token = std::env::var("GITHUB_TOKEN")
            .ok()
            .or_else(|| std::env::var("GH_TOKEN").ok())
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty());

        Self::new(owner, repo)
            .with_api_base(api_base)
            .with_optional_token(token)
    }

    pub(crate) fn with_api_base(mut self, api_base: impl Into<String>) -> Self {
        self.api_base = api_base.into().trim_end_matches('/').to_owned();
        self
    }

    pub(crate) fn with_optional_token(mut self, token: Option<String>) -> Self {
        self.token = token;
        self
    }

    #[cfg(test)]
    pub(crate) fn with_platform(mut self, os: &'static str, arch: &'static str) -> Self {
        self.os = os;
        self.arch = arch;
        self
    }

    pub(crate) fn repo_slug(&self) -> String {
        format!("{}/{}", self.owner, self.repo)
    }

    fn take_last_meta(&self) -> Option<ReleaseMeta> {
        self.last_meta.lock().ok().and_then(|mut g| g.take())
    }

    fn build_agent(&self, allow_loopback_http: bool) -> Agent {
        let tls = TlsConfig::builder()
            .root_certs(RootCerts::PlatformVerifier)
            .build();
        Agent::config_builder()
            .user_agent(USER_AGENT)
            .tls_config(tls)
            .https_only(!allow_loopback_http)
            .timeout_resolve(Some(CONNECT_TIMEOUT))
            .timeout_connect(Some(CONNECT_TIMEOUT))
            .timeout_recv_response(Some(RESPONSE_TIMEOUT))
            .build()
            .into()
    }

    fn fetch_checksum(&self, checksum_asset: &GhAsset, target_asset_name: &str) -> Option<String> {
        let url = checksum_asset.browser_download_url.as_str();
        let allow_http = is_loopback_base(url);
        if !url.starts_with("https://") && !(allow_http && url.starts_with("http://")) {
            warn!(url, "skipping checksum asset with non-HTTPS URL");
            return None;
        }
        let agent = self.build_agent(allow_http);
        let mut req = agent.get(url);
        if let Some(token) = &self.token {
            req = req.header("authorization", &format!("Bearer {token}"));
        }
        let mut resp = match req.call() {
            Ok(resp) => resp,
            Err(err) => {
                warn!(%err, asset = %checksum_asset.name, "failed fetching checksum asset");
                return None;
            }
        };
        let text = match resp
            .body_mut()
            .with_config()
            .limit(MAX_CHECKSUM_BYTES)
            .read_to_string()
        {
            Ok(text) => text,
            Err(err) => {
                warn!(%err, asset = %checksum_asset.name, "failed reading checksum asset body");
                return None;
            }
        };

        if let Some(hex) = parse_sha256_from_sums(&text, target_asset_name) {
            return Some(hex);
        }
        if checksum_asset
            .name
            .eq_ignore_ascii_case(&format!("{target_asset_name}.sha256"))
        {
            let trimmed = text.trim();
            if is_sha256_hex(trimmed) {
                return Some(trimmed.to_ascii_lowercase());
            }
        }
        None
    }
}

impl UpdateSource for HergoGitHubSource {
    fn fetch_latest(&self) -> gpui_updater_core::Result<Release> {
        let url = format!(
            "{}/repos/{}/{}/releases?per_page=10",
            self.api_base, self.owner, self.repo
        );
        let agent = self.build_agent(is_loopback_base(&self.api_base));
        let mut req = agent
            .get(&url)
            .header("accept", "application/vnd.github+json")
            .header("x-github-api-version", "2022-11-28");
        if let Some(token) = &self.token {
            req = req.header("authorization", &format!("Bearer {token}"));
        }

        let mut resp = req
            .call()
            .map_err(|e| UpdaterError::Http(format!("GET {url} -> {e}")))?;
        let releases: Vec<GhRelease> = resp
            .body_mut()
            .read_json()
            .map_err(|e| UpdaterError::Parse(format!("invalid GitHub releases JSON: {e}")))?;

        let (best, version) = pick_highest_release(&releases).ok_or_else(|| {
            UpdaterError::Parse("repository has no published non-prerelease releases".to_owned())
        })?;

        let release_page = best
            .html_url
            .as_deref()
            .map(str::trim)
            .filter(|s| s.starts_with("https://") || s.starts_with("http://"))
            .map(str::to_owned)
            .unwrap_or_else(|| {
                format!(
                    "https://github.com/{}/{}/releases/tag/{}",
                    self.owner, self.repo, best.tag_name
                )
            });

        let selected = select_platform_asset(&best.assets, self.os, self.arch);
        let (asset, sha256, has_platform_asset) = match selected {
            Some(picked) => {
                let sha256 = find_checksum_asset(&best.assets, &picked.name)
                    .and_then(|sums| self.fetch_checksum(sums, &picked.name));
                (
                    gpui_updater_core::Asset::new(
                        picked.name.clone(),
                        picked.browser_download_url.clone(),
                        picked.size,
                    ),
                    sha256,
                    true,
                )
            }
            None => (
                gpui_updater_core::Asset::new("", release_page.clone(), 0),
                None,
                false,
            ),
        };

        let published_date = best.published_at.as_deref().and_then(extract_iso_date);

        if let Ok(mut guard) = self.last_meta.lock() {
            *guard = Some(ReleaseMeta {
                tag_name: best.tag_name.clone(),
                published_date,
                has_platform_asset,
            });
        }

        let mut release = Release::new(version, asset).with_release_url(release_page);
        if let Some(notes) = best
            .body
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or_else(|| {
                best.name
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
            })
        {
            release = release.with_notes(notes);
        }
        if let Some(sha256) = sha256 {
            release = release.with_sha256(sha256);
        }

        Ok(release)
    }
}

enum UpdateCommand {
    Check { manual: bool },
    DownloadAndInstall,
    SetAutoCheck(bool),
}

struct ActiveRelease {
    release: Release,
    info: UpdateReleaseInfo,
}

/// Long-lived handle owned by `herdr-ui` to trigger manual/automatic GitHub
/// update checks, downloads, cancellations, and installs.
#[derive(Clone)]
pub struct UpdateSupervisor {
    cmd_tx: mpsc::UnboundedSender<UpdateCommand>,
    cancel_slot: Arc<Mutex<Option<CancelToken>>>,
}

impl UpdateSupervisor {
    /// Spawns the background update loop on `runtime` and returns the handle
    /// plus an unbounded receiver of [`AppUpdateState`] snapshots.
    #[must_use]
    pub fn spawn(
        runtime: &tokio::runtime::Handle,
        prefs: Arc<PrefsStore>,
    ) -> (Self, mpsc::UnboundedReceiver<AppUpdateState>) {
        let (state_tx, state_rx) = mpsc::unbounded_channel();
        let (cmd_tx, mut cmd_rx) = mpsc::unbounded_channel();
        let cancel_slot = Arc::new(Mutex::new(None));

        let supervisor = Self {
            cmd_tx,
            cancel_slot: Arc::clone(&cancel_slot),
        };

        let source = HergoGitHubSource::from_env();
        let repo_slug = source.repo_slug();
        let current_version = env!("CARGO_PKG_VERSION").to_owned();

        runtime.spawn(async move {
            let source_cleanup = source.clone();
            let version_cleanup = current_version.clone();
            let _ = tokio::task::spawn_blocking(move || {
                if let Ok(engine) = build_engine(source_cleanup, &version_cleanup) {
                    engine.remove_leftovers();
                }
            })
            .await;

            let mut state = AppUpdateState {
                current_version: current_version.clone(),
                repo: repo_slug,
                status: AppUpdateStatus::Idle,
                last_checked_unix_secs: None,
            };
            let mut active_release: Option<ActiveRelease> = None;
            let mut auto_check = prefs.settings().auto_check_updates;
            let mut next_check_at = tokio::time::Instant::now() + INITIAL_CHECK_DELAY;

            loop {
                let cmd = tokio::select! {
                    maybe_cmd = cmd_rx.recv() => match maybe_cmd {
                        Some(cmd) => cmd,
                        None => break,
                    },
                    () = tokio::time::sleep_until(next_check_at) => {
                        if auto_check && !state.is_busy() {
                            UpdateCommand::Check { manual: false }
                        } else {
                            next_check_at = tokio::time::Instant::now() + CHECK_INTERVAL;
                            continue;
                        }
                    }
                };

                match cmd {
                    UpdateCommand::SetAutoCheck(enabled) => {
                        auto_check = enabled;
                    }
                    UpdateCommand::Check { manual } => {
                        if state.is_busy() {
                            continue;
                        }
                        if manual {
                            state.status = AppUpdateStatus::Checking;
                            let _ = state_tx.send(state.clone());
                        }
                        let source_clone = source.clone();
                        let current_ver = current_version.clone();
                        let outcome = tokio::task::spawn_blocking(move || {
                            run_check(source_clone, &current_ver)
                        })
                        .await;

                        match outcome {
                            Ok(Ok(Some(found))) => {
                                info!(version = %found.info.version, can_install = found.info.can_install, "GitHub update available");
                                state.last_checked_unix_secs = Some(now_unix_secs());
                                state.status = AppUpdateStatus::Available(found.info.clone());
                                active_release = Some(found);
                                next_check_at = tokio::time::Instant::now() + CHECK_INTERVAL;
                                let _ = state_tx.send(state.clone());
                            }
                            Ok(Ok(None)) => {
                                state.last_checked_unix_secs = Some(now_unix_secs());
                                active_release = None;
                                state.status = AppUpdateStatus::UpToDate;
                                next_check_at = tokio::time::Instant::now() + CHECK_INTERVAL;
                                if manual || !matches!(state.status, AppUpdateStatus::Idle) {
                                    let _ = state_tx.send(state.clone());
                                }
                            }
                            Ok(Err(err)) => {
                                warn!(%err, manual, "GitHub update check failed");
                                next_check_at = tokio::time::Instant::now() + RETRY_INTERVAL;
                                if manual {
                                    state.status = AppUpdateStatus::Error {
                                        message: err,
                                        release_url: active_release
                                            .as_ref()
                                            .map(|r| r.info.release_url.clone()),
                                    };
                                    let _ = state_tx.send(state.clone());
                                }
                            }
                            Err(err) => {
                                warn!(%err, "GitHub update check task panicked");
                                next_check_at = tokio::time::Instant::now() + RETRY_INTERVAL;
                                if manual {
                                    state.status = AppUpdateStatus::Error {
                                        message: format!("Update check task failed: {err}"),
                                        release_url: None,
                                    };
                                    let _ = state_tx.send(state.clone());
                                }
                            }
                        }
                    }
                    UpdateCommand::DownloadAndInstall => {
                        if state.is_busy() {
                            continue;
                        }
                        let Some(target) = active_release.as_ref() else {
                            continue;
                        };
                        if !target.info.can_install {
                            continue;
                        }

                        let release_core = target.release.clone();
                        let release_info = target.info.clone();
                        let token = CancelToken::new();
                        if let Ok(mut guard) = cancel_slot.lock() {
                            *guard = Some(token.clone());
                        }

                        state.status = AppUpdateStatus::Downloading {
                            release: release_info.clone(),
                            downloaded: 0,
                            total: release_info.asset_size,
                        };
                        let _ = state_tx.send(state.clone());

                        let source_clone = source.clone();
                        let current_ver = current_version.clone();
                        let state_tx_progress = state_tx.clone();
                        let state_template = state.clone();
                        let info_for_task = release_info.clone();

                        let install_result = tokio::task::spawn_blocking(move || {
                            run_download_and_install(
                                source_clone,
                                &current_ver,
                                &release_core,
                                &info_for_task,
                                &token,
                                &state_tx_progress,
                                &state_template,
                            )
                        })
                        .await;

                        if let Ok(mut guard) = cancel_slot.lock() {
                            *guard = None;
                        }

                        match install_result {
                            Ok(Ok(restart_path)) => {
                                info!(version = %release_info.version, ?restart_path, "app update installed and staged");
                                state.status = AppUpdateStatus::ReadyToRestart {
                                    release: release_info,
                                    restart_path,
                                };
                                let _ = state_tx.send(state.clone());
                            }
                            Ok(Err(DownloadOutcome::Cancelled)) => {
                                info!("app update download cancelled");
                                state.status = AppUpdateStatus::Available(release_info);
                                let _ = state_tx.send(state.clone());
                            }
                            Ok(Err(DownloadOutcome::Failed(message))) => {
                                warn!(%message, "app update download/install failed");
                                state.status = AppUpdateStatus::Error {
                                    message,
                                    release_url: Some(release_info.release_url),
                                };
                                let _ = state_tx.send(state.clone());
                            }
                            Err(err) => {
                                state.status = AppUpdateStatus::Error {
                                    message: format!("Update task failed: {err}"),
                                    release_url: Some(release_info.release_url),
                                };
                                let _ = state_tx.send(state.clone());
                            }
                        }
                    }
                }
            }
        });

        (supervisor, state_rx)
    }

    pub fn check_now(&self) {
        let _ = self.cmd_tx.send(UpdateCommand::Check { manual: true });
    }

    pub fn download_and_install(&self) {
        let _ = self.cmd_tx.send(UpdateCommand::DownloadAndInstall);
    }

    pub fn cancel_download(&self) {
        if let Ok(guard) = self.cancel_slot.lock()
            && let Some(token) = guard.as_ref()
        {
            token.cancel();
        }
    }

    pub fn set_auto_check(&self, enabled: bool) {
        let _ = self.cmd_tx.send(UpdateCommand::SetAutoCheck(enabled));
    }
}

enum DownloadOutcome {
    Cancelled,
    Failed(String),
}

fn build_engine(
    source: HergoGitHubSource,
    current_version: &str,
) -> Result<UpdateEngine<HergoGitHubSource>, String> {
    let version = Version::parse(current_version)
        .map_err(|e| format!("invalid current app version `{current_version}`: {e}"))?;
    let mut cfg = EngineConfig::new(version)
        .verification(Verification::BestEffort)
        .code_signing(CodeSigning::MatchInstalled)
        .bundle_version(BundleVersion::MustMatch);
    if let Some(cache_dir) = dirs::cache_dir() {
        cfg = cfg.download_dir(cache_dir.join("hergo").join("updates"));
    }
    Ok(UpdateEngine::new(source, cfg))
}

fn run_check(
    source: HergoGitHubSource,
    current_version: &str,
) -> Result<Option<ActiveRelease>, String> {
    let source_handle = source.clone();
    let engine = build_engine(source, current_version)?;
    let Some(release) = engine.check().map_err(|e| e.to_string())? else {
        let _ = source_handle.take_last_meta();
        return Ok(None);
    };

    let meta = source_handle.take_last_meta();
    let tag_name = meta
        .as_ref()
        .map(|m| m.tag_name.clone())
        .unwrap_or_else(|| format!("v{}", release.version));
    let published_date = meta.as_ref().and_then(|m| m.published_date.clone());
    let has_platform_asset = meta.as_ref().is_some_and(|m| m.has_platform_asset);

    let (can_install, install_unavailable_reason) =
        evaluate_installability(&engine, &release, has_platform_asset);

    let asset_name = has_platform_asset.then(|| release.asset.name.clone());
    let asset_size = (has_platform_asset && release.asset.size > 0).then_some(release.asset.size);
    let release_url = release.release_url.clone().unwrap_or_else(|| {
        format!(
            "https://github.com/{}/releases/tag/{tag_name}",
            source_handle.repo_slug()
        )
    });

    let info = UpdateReleaseInfo {
        version: release.version.to_string(),
        tag_name,
        notes: release.notes.clone(),
        release_url,
        asset_name,
        asset_size,
        published_date,
        can_install,
        install_unavailable_reason,
    };

    Ok(Some(ActiveRelease { release, info }))
}

fn evaluate_installability(
    engine: &UpdateEngine<HergoGitHubSource>,
    release: &Release,
    has_platform_asset: bool,
) -> (bool, Option<String>) {
    if !has_platform_asset || !is_installable_asset(std::env::consts::OS, &release.asset.name) {
        return (
            false,
            Some(
                "In-app installation is not available for this package format; download the release archive from GitHub."
                    .to_owned(),
            ),
        );
    }

    match engine.ownership(&OwnershipHints::default()) {
        Ownership::SelfUpdate => {}
        other => {
            return (
                false,
                Some(format!(
                    "This installation is managed externally ({other:?}); update through your package manager or download from GitHub."
                )),
            );
        }
    }

    if let Err(err) = engine.check_location(release) {
        return (false, Some(friendly_location_reason(&err)));
    }

    (true, None)
}

fn friendly_location_reason(err: &UpdaterError) -> String {
    match err {
        UpdaterError::Location(msg) => {
            if msg.to_ascii_lowercase().contains(".app") {
                "In-app updates require a bundled .app installation; download the release from GitHub."
                    .to_owned()
            } else {
                format!("Cannot update from the current location: {msg}")
            }
        }
        UpdaterError::Permission(msg) => {
            format!(
                "Cannot write to the application directory ({msg}). Download from GitHub instead."
            )
        }
        other => other.to_string(),
    }
}

fn run_download_and_install(
    source: HergoGitHubSource,
    current_version: &str,
    release: &Release,
    info: &UpdateReleaseInfo,
    cancel: &CancelToken,
    state_tx: &mpsc::UnboundedSender<AppUpdateState>,
    state_template: &AppUpdateState,
) -> Result<Option<std::path::PathBuf>, DownloadOutcome> {
    let engine = build_engine(source, current_version).map_err(DownloadOutcome::Failed)?;

    let mut last_emit = std::time::Instant::now() - PROGRESS_THROTTLE;
    let artifact = engine
        .download_cancellable(release, cancel, |downloaded, total| {
            let now = std::time::Instant::now();
            let done = total.is_some_and(|t| t > 0 && downloaded >= t);
            if done || now.duration_since(last_emit) >= PROGRESS_THROTTLE {
                last_emit = now;
                let mut next = state_template.clone();
                next.status = AppUpdateStatus::Downloading {
                    release: info.clone(),
                    downloaded,
                    total: total.or(info.asset_size),
                };
                let _ = state_tx.send(next);
            }
        })
        .map_err(|err| match err {
            UpdaterError::Cancelled => DownloadOutcome::Cancelled,
            other => DownloadOutcome::Failed(other.to_string()),
        })?;

    let mut installing = state_template.clone();
    installing.status = AppUpdateStatus::Installing {
        release: info.clone(),
    };
    let _ = state_tx.send(installing);

    let installed = engine
        .install(&artifact)
        .map_err(|err| DownloadOutcome::Failed(err.to_string()))?;
    Ok(installed.restart_path)
}

fn parse_repo_slug(override_val: Option<&str>, default_slug: &str) -> (String, String) {
    if let Some(raw) = override_val {
        let trimmed = raw.trim();
        let mut parts = trimmed.split('/');
        if let (Some(owner), Some(repo), None) = (parts.next(), parts.next(), parts.next())
            && !owner.is_empty()
            && !repo.is_empty()
        {
            return (owner.to_owned(), repo.to_owned());
        }
    }
    let (owner, repo) = default_slug
        .split_once('/')
        .expect("default repo must be owner/repo");
    (owner.to_owned(), repo.to_owned())
}

fn is_loopback_base(url: &str) -> bool {
    let lower = url.trim().to_ascii_lowercase();
    lower.starts_with("http://127.0.0.1")
        || lower.starts_with("http://localhost")
        || lower.starts_with("http://[::1]")
}

fn is_sha256_hex(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

fn parse_sha256_from_sums(sums: &str, asset_name: &str) -> Option<String> {
    let target = asset_name.trim();
    for line in sums.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        // Format: `<hex>  <name>` or `<hex> *<name>` or `<hex> <name>`
        let mut parts = line.splitn(2, char::is_whitespace);
        if let (Some(hash), Some(rest)) = (parts.next(), parts.next())
            && is_sha256_hex(hash)
        {
            let name = rest.trim().trim_start_matches('*');
            let base = name.rsplit(['/', '\\']).next().unwrap_or(name);
            if name == target || base == target {
                return Some(hash.to_ascii_lowercase());
            }
        }
        // BSD format: `SHA256 (<name>) = <hex>`
        if let Some(after_prefix) = line.strip_prefix("SHA256 (")
            && let Some((name, hash)) = after_prefix.split_once(") = ")
            && is_sha256_hex(hash.trim())
            && (name.trim() == target || name.trim().rsplit(['/', '\\']).next() == Some(target))
        {
            return Some(hash.trim().to_ascii_lowercase());
        }
    }
    None
}

fn extract_iso_date(rfc3339: &str) -> Option<String> {
    let date = rfc3339.trim().get(..10)?;
    let bytes = date.as_bytes();
    if bytes.len() == 10
        && bytes[4] == b'-'
        && bytes[7] == b'-'
        && bytes[..4].iter().all(u8::is_ascii_digit)
        && bytes[5..7].iter().all(u8::is_ascii_digit)
        && bytes[8..10].iter().all(u8::is_ascii_digit)
    {
        Some(date.to_owned())
    } else {
        None
    }
}

fn now_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Parses release tags such as `v0.2.0`, `rust-v0.2.0`, `hergo-v1.0.0-rc.1`, or `0.3.1`.
pub(crate) fn parse_release_tag(tag: &str) -> Option<Version> {
    let mut s = tag.trim();
    for prefix in ["rust-", "hergo-"] {
        if s.len() >= prefix.len() && s[..prefix.len()].eq_ignore_ascii_case(prefix) {
            s = &s[prefix.len()..];
            break;
        }
    }
    if let Some(rest) = s.strip_prefix('v').or_else(|| s.strip_prefix('V')) {
        s = rest;
    }
    Version::parse(s).ok()
}

/// Picks the highest non-draft, non-prerelease GitHub release by semantic version.
pub(crate) fn pick_highest_release(releases: &[GhRelease]) -> Option<(&GhRelease, Version)> {
    let mut best: Option<(&GhRelease, Version)> = None;
    for release in releases {
        if release.draft || release.prerelease {
            continue;
        }
        let Some(version) = parse_release_tag(&release.tag_name) else {
            continue;
        };
        let replace = match &best {
            None => true,
            Some((_, best_ver)) => version > *best_ver,
        };
        if replace {
            best = Some((release, version));
        }
    }
    best
}

fn is_sidecar_asset(name_lower: &str) -> bool {
    name_lower.ends_with(".sha256")
        || name_lower.contains("sha256sums")
        || name_lower.ends_with(".minisig")
        || name_lower.ends_with(".sig")
        || name_lower.ends_with(".delta")
        || name_lower.ends_with(".blockmap")
}

fn arch_tokens(arch: &str) -> &'static [&'static str] {
    match arch {
        "aarch64" | "arm64" => &["arm64", "aarch64"],
        "x86_64" | "amd64" | "x64" => &["x86_64", "amd64", "x64"],
        _ => &[],
    }
}

fn matches_arch(name_lower: &str, arch: &str) -> bool {
    arch_tokens(arch).iter().any(|tok| name_lower.contains(tok))
}

/// Selects the best release asset for `(os, arch)`.
pub(crate) fn select_platform_asset<'a>(
    assets: &'a [GhAsset],
    os: &str,
    arch: &str,
) -> Option<&'a GhAsset> {
    let candidates: Vec<&GhAsset> = assets
        .iter()
        .filter(|a| !is_sidecar_asset(&a.name.to_ascii_lowercase()))
        .collect();

    match os {
        "macos" => candidates
            .iter()
            .copied()
            .filter(|a| a.name.to_ascii_lowercase().ends_with(".dmg"))
            .max_by_key(|a| {
                let lower = a.name.to_ascii_lowercase();
                if matches_arch(&lower, arch) {
                    3u8
                } else if lower.contains("universal") {
                    2
                } else {
                    1
                }
            }),
        "linux" => candidates
            .iter()
            .copied()
            .filter(|a| {
                let lower = a.name.to_ascii_lowercase();
                !lower.ends_with(".app.tar.gz")
                    && !lower.contains("macos")
                    && !lower.contains("darwin")
                    && (lower.ends_with(".tar.gz") || lower.ends_with(".appimage"))
            })
            .max_by_key(|a| {
                let lower = a.name.to_ascii_lowercase();
                let is_tar = lower.ends_with(".tar.gz");
                let has_linux = lower.contains("linux");
                let has_arch = matches_arch(&lower, arch);
                match (is_tar, has_linux, has_arch) {
                    (true, true, true) => 5u8,
                    (false, _, true) => 4,
                    (true, true, false) => 3,
                    (true, false, true) => 2,
                    _ => 1,
                }
            }),
        "windows" => candidates
            .iter()
            .copied()
            .filter(|a| {
                let lower = a.name.to_ascii_lowercase();
                lower.ends_with(".msi")
                    || lower.ends_with(".exe")
                    || (lower.ends_with(".zip") && lower.contains("windows"))
            })
            .max_by_key(|a| {
                let lower = a.name.to_ascii_lowercase();
                let is_native = lower.ends_with(".msi") || lower.ends_with(".exe");
                let has_arch = matches_arch(&lower, arch);
                match (is_native, has_arch) {
                    (true, true) => 4u8,
                    (true, false) => 3,
                    (false, true) => 2,
                    (false, false) => 1,
                }
            }),
        _ => None,
    }
}

/// Returns whether the selected asset extension supports in-app replacement on `os`.
pub(crate) fn is_installable_asset(os: &str, asset_name: &str) -> bool {
    let lower = asset_name.to_ascii_lowercase();
    match os {
        "macos" => lower.ends_with(".dmg"),
        "linux" => lower.ends_with(".tar.gz") || lower.ends_with(".appimage"),
        "windows" => lower.ends_with(".exe") || lower.ends_with(".msi"),
        _ => false,
    }
}

/// Finds the best checksum sidecar asset for `asset_name`.
pub(crate) fn find_checksum_asset<'a>(
    assets: &'a [GhAsset],
    asset_name: &str,
) -> Option<&'a GhAsset> {
    let exact_sha = format!("{asset_name}.sha256");
    if let Some(found) = assets
        .iter()
        .find(|a| a.name.eq_ignore_ascii_case(&exact_sha))
    {
        return Some(found);
    }
    if let Some(found) = assets
        .iter()
        .find(|a| a.name.eq_ignore_ascii_case("SHA256SUMS"))
    {
        return Some(found);
    }
    let asset_lower = asset_name.to_ascii_lowercase();
    let asset_tokens: Vec<&str> = [
        "macos",
        "darwin",
        "linux",
        "windows",
        "arm64",
        "aarch64",
        "x86_64",
        "amd64",
        "universal",
    ]
    .into_iter()
    .filter(|tok| asset_lower.contains(tok))
    .collect();

    assets
        .iter()
        .filter(|a| a.name.to_ascii_uppercase().ends_with("SHA256SUMS"))
        .max_by_key(|a| {
            let lower = a.name.to_ascii_lowercase();
            asset_tokens
                .iter()
                .filter(|tok| lower.contains(**tok))
                .count()
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::thread;

    fn asset(name: &str) -> GhAsset {
        GhAsset {
            name: name.to_owned(),
            browser_download_url: format!("https://example.invalid/{name}"),
            size: 1024,
        }
    }

    fn release(tag: &str, draft: bool, prerelease: bool, names: &[&str]) -> GhRelease {
        GhRelease {
            tag_name: tag.to_owned(),
            name: Some(format!("Hergo {tag}")),
            body: Some(format!("Notes for {tag}")),
            draft,
            prerelease,
            html_url: Some(format!(
                "https://github.com/Maidang1/hergo/releases/tag/{tag}"
            )),
            published_at: Some("2026-12-15T10:00:00Z".to_owned()),
            assets: names.iter().map(|n| asset(n)).collect(),
        }
    }

    #[test]
    fn parses_v_and_rust_v_release_tags() {
        assert_eq!(parse_release_tag("v0.2.0"), Some(Version::new(0, 2, 0)));
        assert_eq!(
            parse_release_tag("rust-v0.2.0"),
            Some(Version::new(0, 2, 0))
        );
        assert_eq!(
            parse_release_tag("hergo-v1.0.0-rc.1"),
            Some(Version::parse("1.0.0-rc.1").unwrap())
        );
        assert_eq!(parse_release_tag("0.3.1"), Some(Version::new(0, 3, 1)));
        assert_eq!(parse_release_tag("nightly"), None);
        assert_eq!(parse_release_tag("rust-latest"), None);
    }

    #[test]
    fn picks_highest_published_release_ignoring_drafts_and_prereleases() {
        let releases = vec![
            release("rust-v9.9.9", true, false, &[]),
            release("rust-v2.0.0-rc.1", false, true, &[]),
            release("v0.0.25", false, false, &[]),
            release("rust-v0.2.0", false, false, &[]),
            release("rust-v0.1.9", false, false, &[]),
        ];
        let (picked, ver) = pick_highest_release(&releases).unwrap();
        assert_eq!(picked.tag_name, "rust-v0.2.0");
        assert_eq!(ver, Version::new(0, 2, 0));
    }

    #[test]
    fn selects_platform_assets_and_skips_sidecars() {
        let mac_assets = vec![
            asset("Herdr-UI-0.2.0-macos-arm64.app.tar.gz"),
            asset("Herdr-UI-0.2.0-macos-arm64-SHA256SUMS"),
            asset("Herdr-UI-0.2.0-macos-universal.dmg"),
            asset("Herdr-UI-0.2.0-macos-arm64.dmg"),
            asset("Herdr-UI-0.2.0-macos-arm64.dmg.delta"),
        ];
        assert_eq!(
            select_platform_asset(&mac_assets, "macos", "aarch64")
                .unwrap()
                .name,
            "Herdr-UI-0.2.0-macos-arm64.dmg"
        );
        assert_eq!(
            select_platform_asset(&mac_assets, "macos", "x86_64")
                .unwrap()
                .name,
            "Herdr-UI-0.2.0-macos-universal.dmg"
        );
        assert!(is_installable_asset(
            "macos",
            "Herdr-UI-0.2.0-macos-arm64.dmg"
        ));
        assert!(!is_installable_asset(
            "macos",
            "Herdr-UI-0.2.0-macos-arm64.app.tar.gz"
        ));

        let linux_assets = vec![
            asset("Herdr-UI-0.2.0-macos-arm64.app.tar.gz"),
            asset("herdr-ui-0.2.0-linux-x86_64.tar.gz"),
            asset("herdr-ui-0.2.0-linux-x86_64-SHA256SUMS"),
        ];
        assert_eq!(
            select_platform_asset(&linux_assets, "linux", "x86_64")
                .unwrap()
                .name,
            "herdr-ui-0.2.0-linux-x86_64.tar.gz"
        );
        assert!(is_installable_asset(
            "linux",
            "herdr-ui-0.2.0-linux-x86_64.tar.gz"
        ));

        let win_assets = vec![
            asset("herdr-ui-0.2.0-windows-x86_64.zip"),
            asset("herdr-ui-0.2.0-windows-x86_64-SHA256SUMS"),
        ];
        assert_eq!(
            select_platform_asset(&win_assets, "windows", "x86_64")
                .unwrap()
                .name,
            "herdr-ui-0.2.0-windows-x86_64.zip"
        );
        assert!(!is_installable_asset(
            "windows",
            "herdr-ui-0.2.0-windows-x86_64.zip"
        ));
        assert!(is_installable_asset(
            "windows",
            "herdr-ui-0.2.0-windows-x86_64-setup.exe"
        ));
    }

    #[test]
    fn finds_best_checksum_asset_for_selected_platform() {
        let assets = vec![
            asset("herdr-ui-0.2.0-linux-x86_64-SHA256SUMS"),
            asset("Herdr-UI-0.2.0-macos-arm64-SHA256SUMS"),
        ];
        assert_eq!(
            find_checksum_asset(&assets, "Herdr-UI-0.2.0-macos-arm64.dmg")
                .unwrap()
                .name,
            "Herdr-UI-0.2.0-macos-arm64-SHA256SUMS"
        );

        let generic = vec![asset("SHA256SUMS"), asset("app.dmg.sha256")];
        assert_eq!(
            find_checksum_asset(&generic, "app.dmg").unwrap().name,
            "app.dmg.sha256"
        );
        assert_eq!(
            find_checksum_asset(&generic, "other.dmg").unwrap().name,
            "SHA256SUMS"
        );
    }

    #[test]
    fn check_against_loopback_github_api_parses_release_and_checksum() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let base_url = format!("http://{addr}");
        let expected_sha = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

        let base_for_server = base_url.clone();
        let server = thread::spawn(move || {
            for _ in 0..4 {
                let Ok((mut stream, _)) = listener.accept() else {
                    break;
                };
                let mut buf = [0u8; 4096];
                let n = stream.read(&mut buf).unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let path = req
                    .lines()
                    .next()
                    .and_then(|line| line.split_whitespace().nth(1))
                    .unwrap_or("/");
                let (status, content_type, body) = if path
                    .starts_with("/repos/Maidang1/hergo/releases")
                {
                    (
                        "200 OK",
                        "application/json",
                        format!(
                            r#"[{{
                                "tag_name": "rust-v0.2.0",
                                "name": "Hergo rust-v0.2.0",
                                "body": "Added GitHub update checks.",
                                "draft": false,
                                "prerelease": false,
                                "html_url": "https://github.com/Maidang1/hergo/releases/tag/rust-v0.2.0",
                                "published_at": "2026-12-15T12:00:00Z",
                                "assets": [
                                    {{
                                        "name": "Herdr-UI-0.2.0-macos-arm64.dmg",
                                        "browser_download_url": "{base_for_server}/downloads/Herdr-UI-0.2.0-macos-arm64.dmg",
                                        "size": 12345678
                                    }},
                                    {{
                                        "name": "Herdr-UI-0.2.0-macos-arm64-SHA256SUMS",
                                        "browser_download_url": "{base_for_server}/downloads/Herdr-UI-0.2.0-macos-arm64-SHA256SUMS",
                                        "size": 128
                                    }}
                                ]
                            }}]"#
                        ),
                    )
                } else if path == "/downloads/Herdr-UI-0.2.0-macos-arm64-SHA256SUMS" {
                    (
                        "200 OK",
                        "text/plain",
                        format!("{expected_sha}  Herdr-UI-0.2.0-macos-arm64.dmg\n"),
                    )
                } else {
                    ("404 Not Found", "text/plain", "not found".to_owned())
                };
                let response = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(response.as_bytes());
            }
        });

        let source = HergoGitHubSource::new("Maidang1", "hergo")
            .with_api_base(base_url.clone())
            .with_platform("macos", "aarch64");
        let found = run_check(source, "0.1.0").unwrap().unwrap();
        assert_eq!(found.info.version, "0.2.0");
        assert_eq!(found.info.tag_name, "rust-v0.2.0");
        assert_eq!(found.info.published_date.as_deref(), Some("2026-12-15"));
        assert_eq!(
            found.info.asset_name.as_deref(),
            Some("Herdr-UI-0.2.0-macos-arm64.dmg")
        );
        assert_eq!(found.info.asset_size, Some(12_345_678));
        assert_eq!(found.release.sha256.as_deref(), Some(expected_sha));
        assert_eq!(
            found.info.notes.as_deref(),
            Some("Added GitHub update checks.")
        );

        let same = HergoGitHubSource::new("Maidang1", "hergo")
            .with_api_base(base_url)
            .with_platform("macos", "aarch64");
        assert!(run_check(same, "0.2.0").unwrap().is_none());

        server.join().unwrap();
    }
}
