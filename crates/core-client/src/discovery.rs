//! Discovery of the `hc` (`herdr-core`) sidecar binary, endpoint paths, and auto-start.

use serde::Deserialize;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use tokio::process::Command;

#[derive(Debug, Clone, Default)]
pub struct CoreTarget {
    /// Explicit socket / named-pipe override (`--socket` or `HC_SOCKET`).
    pub socket: Option<PathBuf>,
    /// Named core session (`--session` or `HC_SESSION`).
    pub session: Option<String>,
    /// Explicit `hc` / `herdr-core` binary path (`--hc-bin` or `HC_BIN`).
    pub hc_bin: Option<PathBuf>,
    /// Connect only; do not spawn `<hc> server start` if no daemon is listening.
    pub connect_only: bool,
}

#[derive(Debug, Deserialize, Default)]
struct CoreConfigFile {
    socket: Option<String>,
}

#[derive(Debug, thiserror::Error)]
pub enum DiscoveryError {
    #[error("invalid session name {0:?}")]
    InvalidSession(String),
    #[error("`hc` (`herdr-core`) binary not found (checked bundle, HC_BIN, ~/.local/bin, PATH)")]
    BinaryNotFound,
    #[error("cannot determine home/runtime directory")]
    NoBaseDirs,
    #[error("failed to start `hc server`: {0}")]
    StartFailed(String),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
}

pub fn normalize_session(raw: Option<&str>) -> Result<String, DiscoveryError> {
    let trimmed = raw
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("default");
    if trimmed == "."
        || trimmed == ".."
        || trimmed
            .chars()
            .any(|c| c.is_control() || r#"/\:*?"<>|"#.contains(c))
    {
        return Err(DiscoveryError::InvalidSession(trimmed.to_string()));
    }
    Ok(trimmed.to_string())
}

/// Resolves the `hc` / `herdr-core` executable path.
///
/// Priority:
/// 1. Explicit `CoreTarget.hc_bin`
/// 2. `HC_BIN` / `HERDR_CORE_BIN` environment variables
/// 3. Bundled sidecar adjacent to `current_exe()` (or macOS `../Helpers/{hc,herdr-core}`)
/// 4. `~/.local/bin/{hc,herdr-core}` (and `%LOCALAPPDATA%\Programs\herdr-core` on Windows)
/// 5. `PATH` lookup for `hc` / `herdr-core`
pub fn resolve_hc_binary(explicit: Option<&Path>) -> Result<PathBuf, DiscoveryError> {
    let exe_suffix = if cfg!(windows) { ".exe" } else { "" };
    let names = [format!("hc{exe_suffix}"), format!("herdr-core{exe_suffix}")];

    if let Some(p) = explicit {
        if p.is_file() {
            return Ok(p.to_path_buf());
        }
        return Err(DiscoveryError::BinaryNotFound);
    }

    for var in ["HC_BIN", "HERDR_CORE_BIN"] {
        if let Some(val) = std::env::var_os(var).filter(|v| !v.is_empty()) {
            let p = PathBuf::from(val);
            if p.is_file() {
                return Ok(p);
            }
        }
    }

    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        let dir = dir.to_path_buf();
        #[cfg(target_os = "macos")]
        let dirs_to_check = vec![
            dir.clone(),
            dir.join("../Helpers"),
            dir.join("../Resources"),
        ];
        #[cfg(not(target_os = "macos"))]
        let dirs_to_check = vec![dir];
        for d in dirs_to_check {
            for name in &names {
                let candidate = d.join(name);
                if candidate.is_file() {
                    return Ok(candidate);
                }
            }
        }
    }

    if let Some(home) = dirs::home_dir() {
        for name in &names {
            let candidate = home.join(".local/bin").join(name);
            if candidate.is_file() {
                return Ok(candidate);
            }
        }
    }

    #[cfg(windows)]
    if let Some(local_data) = dirs::data_local_dir() {
        let install_dir = local_data.join("Programs").join("herdr-core");
        for name in &names {
            let candidate = install_dir.join(name);
            if candidate.is_file() {
                return Ok(candidate);
            }
        }
    }

    if let Some(path_var) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_var) {
            for name in &names {
                let candidate = dir.join(name);
                if candidate.is_file() {
                    return Ok(candidate);
                }
            }
        }
    }

    Err(DiscoveryError::BinaryNotFound)
}

/// Resolves the `herdr-core` socket or Windows named pipe path using the exact
/// same rules as `herdr-core`'s `paths.rs`.
pub fn resolve_socket_path(target: &CoreTarget) -> Result<PathBuf, DiscoveryError> {
    if let Some(sock) = &target.socket {
        return Ok(sock.clone());
    }
    if let Some(env_sock) = std::env::var_os("HC_SOCKET").filter(|v| !v.is_empty()) {
        return Ok(PathBuf::from(env_sock));
    }

    let session_env = std::env::var("HC_SESSION").ok();
    let session = normalize_session(target.session.as_deref().or(session_env.as_deref()))?;

    let (state_home, config_home) = platform_data_dirs().ok_or(DiscoveryError::NoBaseDirs)?;
    let config_root = env_path("XDG_CONFIG_HOME").unwrap_or(config_home);
    let config_path = config_root.join("herdr-core").join("config.toml");
    if let Ok(text) = std::fs::read_to_string(&config_path)
        && let Ok(cfg) = toml::from_str::<CoreConfigFile>(&text)
        && let Some(sock) = cfg.socket.filter(|s| !s.is_empty())
    {
        return Ok(PathBuf::from(sock));
    }

    let state_root = env_path("XDG_STATE_HOME").unwrap_or(state_home);
    let state_dir = state_root.join("herdr-core").join(&session);
    Ok(platform_socket_path(&state_dir, &session))
}

fn env_path(var: &str) -> Option<PathBuf> {
    std::env::var_os(var)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

#[cfg(unix)]
fn platform_data_dirs() -> Option<(PathBuf, PathBuf)> {
    let home = dirs::home_dir()?;
    Some((home.join(".local/state"), home.join(".config")))
}

#[cfg(windows)]
fn platform_data_dirs() -> Option<(PathBuf, PathBuf)> {
    let local = dirs::data_local_dir()?;
    let roaming = dirs::config_dir()?;
    Some((local, roaming))
}

#[cfg(unix)]
fn platform_socket_path(state_dir: &Path, session: &str) -> PathBuf {
    if let Some(run) = env_path("XDG_RUNTIME_DIR") {
        return run.join("herdr-core").join(format!("{session}.sock"));
    }
    #[cfg(target_os = "linux")]
    {
        let uid = unsafe { libc_getuid_fallback() };
        let run_user = PathBuf::from(format!("/run/user/{uid}"));
        if run_user.is_dir() {
            return run_user.join("herdr-core").join(format!("{session}.sock"));
        }
    }
    state_dir.join(format!("{session}.sock"))
}

#[cfg(all(unix, target_os = "linux"))]
unsafe fn libc_getuid_fallback() -> u32 {
    // Avoid adding a libc dependency just for getuid; read /proc/self/status if needed.
    std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|s| {
            s.lines()
                .find(|l| l.starts_with("Uid:"))
                .and_then(|l| l.split_whitespace().nth(1))
                .and_then(|v| v.parse().ok())
        })
        .unwrap_or(1000)
}

#[cfg(windows)]
fn platform_socket_path(_state_dir: &Path, session: &str) -> PathBuf {
    let user: String = std::env::var("USERNAME")
        .unwrap_or_default()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect();
    PathBuf::from(format!(r"\\.\pipe\herdr-core-{user}-{session}.sock"))
}

/// Starts the `hc` server daemon if not already running, using `<hc> server start --json`.
pub async fn start_core_server(target: &CoreTarget) -> Result<(), DiscoveryError> {
    let bin = resolve_hc_binary(target.hc_bin.as_deref())?;
    let mut cmd = Command::new(&bin);
    cmd.args(["server", "start", "--json"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    if let Some(session) = &target.session {
        cmd.env("HC_SESSION", session);
    }
    if let Some(socket) = &target.socket {
        cmd.env("HC_SOCKET", socket);
    }

    let out = cmd.output().await?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        let stdout = String::from_utf8_lossy(&out.stdout);
        return Err(DiscoveryError::StartFailed(format!(
            "exit {:?}: {}{}",
            out.status.code(),
            stderr.trim(),
            if stdout.trim().is_empty() {
                String::new()
            } else {
                format!(" ({})", stdout.trim())
            }
        )));
    }
    Ok(())
}

/// Runs `<hc> update --json` to update (or restart an outdated running) `herdr-core`.
pub async fn run_hc_update(hc_bin: Option<&Path>) -> Result<serde_json::Value, DiscoveryError> {
    let bin = resolve_hc_binary(hc_bin)?;
    let out = Command::new(&bin)
        .args(["update", "--json"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .await?;
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    if !out.status.success() {
        return Err(DiscoveryError::StartFailed(format!(
            "update failed (exit {:?}): {}{}",
            out.status.code(),
            stderr.trim(),
            if stdout.trim().is_empty() {
                String::new()
            } else {
                format!(" ({})", stdout.trim())
            }
        )));
    }
    Ok(serde_json::from_str(stdout.trim())
        .unwrap_or_else(|_| serde_json::json!({ "output": stdout.trim() })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_validation_matches_herdr_core() {
        assert_eq!(normalize_session(None).unwrap(), "default");
        assert_eq!(normalize_session(Some("  ")).unwrap(), "default");
        assert_eq!(normalize_session(Some(" smoke ")).unwrap(), "smoke");
        for bad in [".", "..", "a/b", r"a\b", "a:b", "a\tb"] {
            assert!(normalize_session(Some(bad)).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn explicit_socket_and_session_precedence() {
        let target = CoreTarget {
            socket: Some(PathBuf::from("/tmp/custom.sock")),
            session: Some("ignored".into()),
            ..Default::default()
        };
        assert_eq!(
            resolve_socket_path(&target).unwrap(),
            PathBuf::from("/tmp/custom.sock")
        );
    }
}
