use super::*;
use crate::{
    command::{CommandError, CommandOutput, CommandRunner, default_runner},
    process::{PortCollector, descends_from, parse_listeners, parse_processes, stable_ancestry},
};
use std::{
    collections::BTreeMap,
    fs,
    io::Write,
    path::PathBuf,
    process::{Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicU64, AtomicUsize, Ordering},
    },
};

#[cfg(unix)]
use std::time::Duration;

pub(crate) struct Temp {
    pub path: PathBuf,
}
impl Temp {
    pub fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "herdr-sidebar-{}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&path).unwrap();
        Self { path }
    }
    pub fn path(&self) -> String {
        self.path.to_str().unwrap().into()
    }
    fn git(&self, args: &[&str], input: &str) -> String {
        let mut command = Command::new("git");
        command
            .arg("-C")
            .arg(&self.path)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        for (key, _) in std::env::vars_os() {
            if key.to_string_lossy().starts_with("GIT_") {
                command.env_remove(key);
            }
        }
        command
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", self.path.join("absent-config"));
        let mut child = command.spawn().unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(input.as_bytes())
            .unwrap();
        let out = child.wait_with_output().unwrap();
        assert!(
            out.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap().trim().into()
    }
    fn commit(&self, parent: Option<&str>, message: &str) -> String {
        let tree = self.git(&["hash-object", "-t", "tree", "-w", "--stdin"], "");
        let parent = parent
            .map(|parent| format!("parent {parent}\n"))
            .unwrap_or_default();
        self.git(&["hash-object", "-t", "commit", "-w", "--stdin"], &format!("tree {tree}\n{parent}author Fixture <f@example.invalid> 1 +0000\ncommitter Fixture <f@example.invalid> 1 +0000\n\n{message}\n"))
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

pub(crate) const PROCESSES: &str = "101 1 Fri Oct 23 12:00:00 2026\n201 101 Fri Oct 23 12:01:00 2026\n202 201 Fri Oct 23 12:02:00 2026\n102 1 Fri Oct 23 13:00:00 2026\n302 102 Fri Oct 23 13:01:00 2026\n999 1 Fri Oct 23 14:00:00 2026\n";
const LISTENERS: &str =
    "p201\nn127.0.0.1:3000\nn[::1]:3000\np202\nn*:8000\np302\nn*:4000\np999\nn*:9999\n";
pub(crate) fn out(data: &str) -> Result<CommandOutput, CommandError> {
    Ok(CommandOutput {
        data: data.as_bytes().to_vec(),
        ..CommandOutput::default()
    })
}
pub(crate) fn no_shell() -> ProcessInfo {
    Arc::new(|_, _| Box::pin(async { Ok(None) }))
}
pub(crate) fn source(path: &str) -> Source {
    Source {
        target_id: 1,
        workspaces: vec![WorkspaceSource {
            id: "w".into(),
            path: path.into(),
            machine: None,
            panes: Vec::new(),
        }],
    }
}
fn panes_source() -> Source {
    Source {
        target_id: 1,
        workspaces: vec![
            WorkspaceSource {
                id: "first".into(),
                panes: vec![PaneSource {
                    id: "a".into(),
                    terminal_id: "ta".into(),
                }],
                ..WorkspaceSource::default()
            },
            WorkspaceSource {
                id: "second".into(),
                panes: vec![PaneSource {
                    id: "b".into(),
                    terminal_id: "tb".into(),
                }],
                ..WorkspaceSource::default()
            },
        ],
    }
}

#[tokio::test]
async fn real_branch_divergence_remote_and_no_invented_main() {
    let dir = Temp::new();
    dir.git(&["init", "-b", "feature"], "");
    let base = dir.commit(None, "base");
    dir.git(&["update-ref", "refs/heads/feature", &base], "");
    dir.git(
        &[
            "remote",
            "add",
            "origin",
            "https://user:password@github.com/org/repo.git",
        ],
        "",
    );
    dir.git(&["update-ref", "refs/remotes/origin/feature", &base], "");
    dir.git(&["branch", "--set-upstream-to=origin/feature"], "");
    let local = dir.commit(Some(&base), "local");
    let remote = dir.commit(Some(&base), "remote");
    dir.git(&["update-ref", "refs/heads/feature", &local], "");
    dir.git(&["update-ref", "refs/remotes/origin/feature", &remote], "");
    let info = git::collect_git(&dir.path(), &default_runner()).await;
    assert!(info.git_known);
    assert_eq!(info.branch, "feature");
    assert_eq!((info.ahead, info.behind), (1, 1));
    assert_eq!(info.remote, "github");
    assert_eq!(
        fs::canonicalize(info.repo_root).unwrap(),
        fs::canonicalize(&dir.path).unwrap()
    );
    dir.git(&["checkout", "--detach", "HEAD"], "");
    let detached = git::collect_git(&dir.path(), &default_runner()).await;
    assert!(detached.branch.is_empty() && !detached.git_known && !detached.repo_root.is_empty());
    let missing = git::collect_git(&Temp::new().path(), &default_runner()).await;
    assert!(!missing.git_known && missing.branch.is_empty() && missing.repo_root.is_empty());
    let unborn = Temp::new();
    unborn.git(&["init", "-b", "unborn-topic"], "");
    assert_eq!(
        git::collect_git(&unborn.path(), &default_runner())
            .await
            .branch,
        "unborn-topic"
    );
}

#[test]
fn remote_host_categories_are_exact() {
    for (remote, expected) in [
        ("git@github.com:a/b.git", "github"),
        ("ssh://git@gitlab.com:2222/a/b", "gitlab"),
        ("https://token@WWW.GITHUB.COM/a", "github"),
        ("https://github.com.evil.invalid/a", "git"),
        ("/local/repo", "git"),
        ("https://github.com@evil.invalid/a", "git"),
        ("https://evil.invalid/github.com", "git"),
    ] {
        assert_eq!(git::remote_kind(remote), expected);
    }
}

#[test]
fn sources_and_sha256_fingerprints_follow_snapshot_order() {
    let snapshot = PublishedSnapshot {
        target_id: 7,
        ready: true,
        workspaces: vec![WorkspaceSnapshot {
            id: "w".into(),
            checkout_path: "".into(),
            machine: None,
            tabs: vec![TabSnapshot {
                id: "t".into(),
                panes: vec![
                    PaneSnapshot {
                        id: "first".into(),
                        terminal_id: "one".into(),
                        cwd: "/first".into(),
                    },
                    PaneSnapshot {
                        id: "second".into(),
                        terminal_id: "two".into(),
                        cwd: "/selected".into(),
                    },
                ],
            }],
        }],
        ..PublishedSnapshot::default()
    };
    let source = build_source(&snapshot);
    assert_eq!(source.workspaces[0].path, "/first");
    let hash = fingerprint(&source.workspaces[0]);
    assert_eq!(hash.len(), 64);
    assert_eq!(hash, fingerprint(&source.workspaces[0]));
    let mut modified = source.workspaces[0].clone();
    modified.panes.reverse();
    assert_ne!(hash, fingerprint(&modified));
    modified = source.workspaces[0].clone();
    modified.panes[0].terminal_id = "replaced".into();
    assert_ne!(hash, fingerprint(&modified));
}

#[test]
fn parsers_and_ancestry_reject_ambiguous_or_reused_processes() {
    let before = parse_processes(PROCESSES.as_bytes()).unwrap();
    assert!(descends_from(202, 101, &before));
    assert!(!descends_from(999, 101, &before));
    let mut after = parse_processes(PROCESSES.replace("12:01:00", "12:01:01").as_bytes()).unwrap();
    assert!(!stable_ancestry(202, 101, &before, &after));
    after.remove(&202);
    assert!(!stable_ancestry(202, 101, &before, &after));
    let cycle =
        parse_processes(b"1 2 Fri Oct 23 12:00:00 2026\n2 1 Fri Oct 23 12:00:00 2026\n").unwrap();
    assert!(!descends_from(1, 3, &cycle));
    for bad in [
        "invalid row",
        "1 x Fri Oct 23 12:00:00 2026",
        "1 0 Fri Oct 23 12:00:00 2026\n1 0 Fri Oct 23 12:00:00 2026",
    ] {
        assert!(parse_processes(bad.as_bytes()).is_err());
    }
    for bad in [
        "n*:3000\n",
        "p3\nn*:bad\n",
        "p-1\n",
        "p3\nn*:65536\n",
        "p3\nn*:0\n",
    ] {
        assert!(parse_listeners(bad.as_bytes()).is_err());
    }
}

#[tokio::test]
async fn descendants_win_over_cwd_and_root_rpc_is_cached() {
    let dir = Temp::new();
    let cwd = format!(
        "p201\nn{}\np202\nn{}\np302\nn{}\np999\nn{}\n",
        dir.path(),
        dir.path(),
        dir.path(),
        dir.path()
    );
    let run: CommandRunner = Arc::new(move |name, args| {
        let result = if name == "ps" {
            out(PROCESSES)
        } else if args[0] == "-a" {
            out(&cwd)
        } else {
            out(LISTENERS)
        };
        Box::pin(async move { result })
    });
    let calls = Arc::new(AtomicUsize::new(0));
    let info: ProcessInfo = {
        let calls = calls.clone();
        Arc::new(move |_, pane| {
            calls.fetch_add(1, Ordering::SeqCst);
            Box::pin(async move { Ok(Some(if pane.id == "a" { 101 } else { 102 })) })
        })
    };
    let mut source = panes_source();
    source.workspaces[1].path = dir.path();
    let mut collector = PortCollector::default();
    let (ports, known) = collector
        .collect(&source, &BTreeMap::new(), &run, &info)
        .await;
    assert_eq!(ports["first"], vec![3000, 8000]);
    assert_eq!(ports["second"], vec![4000, 9999]);
    assert!(known.values().all(|v| *v));
    collector
        .collect(&source, &BTreeMap::new(), &run, &info)
        .await;
    assert_eq!(calls.load(Ordering::SeqCst), 2);
    // A different terminal id invalidates pane ownership even with the same pane id.
    source.workspaces[0].panes[0].terminal_id = "new-terminal".into();
    collector
        .collect(&source, &BTreeMap::new(), &run, &info)
        .await;
    assert_eq!(calls.load(Ordering::SeqCst), 3);
}

#[tokio::test]
async fn reused_shell_pid_never_claims_descendants() {
    let changed = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let run: CommandRunner = {
        let changed = changed.clone();
        Arc::new(move |name, args| {
            let result = if name == "ps" {
                out(&if changed.load(Ordering::SeqCst) {
                    PROCESSES.replace("12:00:00", "12:00:01")
                } else {
                    PROCESSES.into()
                })
            } else if args[0] == "-a" {
                out("")
            } else {
                out(LISTENERS)
            };
            Box::pin(async move { result })
        })
    };
    let info: ProcessInfo = Arc::new(|_, _| Box::pin(async { Ok(Some(101)) }));
    let mut source = panes_source();
    source.workspaces.truncate(1);
    let mut collector = PortCollector::default();
    assert_eq!(
        collector
            .collect(&source, &BTreeMap::new(), &run, &info)
            .await
            .0["first"],
        vec![3000, 8000]
    );
    changed.store(true, Ordering::SeqCst);
    for _ in 0..2 {
        let (ports, known) = collector
            .collect(&source, &BTreeMap::new(), &run, &info)
            .await;
        assert!(ports["first"].is_empty());
        assert!(!known["first"]);
    }
}

#[tokio::test]
async fn listener_failure_differs_from_known_empty_and_retains_confirmed_ports() {
    for mode in 0..3 {
        let run: CommandRunner = Arc::new(move |name, args| {
            let result = if name == "ps" {
                out(PROCESSES)
            } else if args[0] == "-a" {
                out("")
            } else if mode == 0 {
                Err(CommandError::Failed(CommandOutput {
                    code: 1,
                    ..CommandOutput::default()
                }))
            } else {
                Ok(CommandOutput {
                    diagnostic: true,
                    data: if mode == 2 {
                        LISTENERS.as_bytes().to_vec()
                    } else {
                        Vec::new()
                    },
                    ..CommandOutput::default()
                })
            };
            Box::pin(async move { result })
        });
        let info: ProcessInfo = Arc::new(|_, _| Box::pin(async { Ok(Some(101)) }));
        let mut source = panes_source();
        source.workspaces.truncate(1);
        let (ports, known) = PortCollector::default()
            .collect(&source, &BTreeMap::new(), &run, &info)
            .await;
        assert_eq!(known.get("first").copied().unwrap_or(false), mode == 0);
        if mode == 2 {
            assert_eq!(ports["first"], vec![3000, 8000]);
        }
    }
}

#[tokio::test]
async fn cwd_fallback_requires_stable_process_and_unique_canonical_directory() {
    let temp = Temp::new();
    let project = temp.path.join("repo");
    let nested = project.join("packages/service");
    let sibling = temp.path.join("repo-other");
    fs::create_dir_all(&nested).unwrap();
    fs::create_dir_all(&sibling).unwrap();
    let project = project.to_str().unwrap().to_string();
    let source = source(&project);
    let roots = BTreeMap::from([("w".into(), project.clone())]);
    for unstable in [false, true] {
        let calls = AtomicUsize::new(0);
        let cwd = format!("p999\nn{}\n", nested.display());
        let run: CommandRunner = Arc::new(move |name, args| {
            let result = if name == "ps" {
                let after = calls.fetch_add(1, Ordering::SeqCst) % 2 == 1;
                out(&if unstable && after {
                    PROCESSES.replace("14:00:00", "14:00:01")
                } else {
                    PROCESSES.into()
                })
            } else if args[0] == "-a" {
                out(&cwd)
            } else {
                out("p999\nn*:9900\n")
            };
            Box::pin(async move { result })
        });
        let (ports, _) = PortCollector::default()
            .collect(&source, &roots, &run, &no_shell())
            .await;
        assert_eq!(ports["w"], if unstable { vec![] } else { vec![9900] });
        let (ports, _) = PortCollector::default()
            .collect(&source, &BTreeMap::new(), &run, &no_shell())
            .await;
        assert!(ports["w"].is_empty());
    }
    use crate::directories::{workspace_directories, workspace_for_directory};
    let candidates = workspace_directories(&source, &roots).await;
    assert_eq!(
        workspace_for_directory(nested.to_str().unwrap(), &candidates)
            .await
            .as_deref(),
        Some("w")
    );
    assert!(
        workspace_for_directory(sibling.to_str().unwrap(), &candidates)
            .await
            .is_none()
    );
    let mut duplicate = source.clone();
    duplicate.workspaces.push(WorkspaceSource {
        id: "duplicate".into(),
        path: project.clone(),
        ..WorkspaceSource::default()
    });
    let roots = BTreeMap::from([
        ("w".into(), project.clone()),
        ("duplicate".into(), project.clone()),
    ]);
    let candidates = workspace_directories(&duplicate, &roots).await;
    assert!(
        workspace_for_directory(&project, &candidates)
            .await
            .is_none()
    );
    #[cfg(unix)]
    {
        let alias = temp.path.join("alias");
        std::os::unix::fs::symlink(&project, &alias).unwrap();
        let candidates = workspace_directories(
            &source,
            &BTreeMap::from([("w".into(), alias.to_str().unwrap().into())]),
        )
        .await;
        assert_eq!(
            workspace_for_directory(nested.to_str().unwrap(), &candidates)
                .await
                .as_deref(),
            Some("w")
        );
        let escape = std::path::Path::new(&project).join("escape");
        std::os::unix::fs::symlink(&sibling, &escape).unwrap();
        assert!(
            workspace_for_directory(escape.to_str().unwrap(), &candidates)
                .await
                .is_none()
        );
    }
}

#[cfg(unix)]
#[tokio::test]
async fn commands_bound_output_time_and_lingering_pipes() {
    use crate::command::{run_command, run_command_within};
    let huge = run_command("/bin/sh", &["-c", "while :; do printf '0123456789012345678901234567890123456789012345678901234567890123456789'; done"]).await;
    assert!(matches!(huge, Err(CommandError::LimitExceeded)));
    let start = tokio::time::Instant::now();
    let result = run_command_within(
        "/bin/sh",
        &["-c", "while :; do :; done"],
        Duration::from_millis(20),
    )
    .await;
    assert!(matches!(result, Err(CommandError::TimedOut)));
    assert!(start.elapsed() < Duration::from_secs(1));
    let start = tokio::time::Instant::now();
    let result = run_command("/bin/sh", &["-c", "sleep 0.4 & exit 0"]).await;
    assert!(matches!(result, Err(CommandError::Stalled)));
    assert!(start.elapsed() < Duration::from_millis(350));
}

#[tokio::test]
async fn inherited_git_environment_cannot_redirect_metadata() {
    const CHILD: &str = "HERDR_SIDEBAR_ENVIRONMENT_CHILD";
    if let Ok(path) = std::env::var(CHILD) {
        let info = git::collect_git(&path, &default_runner()).await;
        assert_eq!(info.branch, "environment-topic");
        assert_eq!(info.remote, "github");
        return;
    }
    let dir = Temp::new();
    dir.git(&["init", "-b", "environment-topic"], "");
    dir.git(
        &["remote", "add", "origin", "git@github.com:org/repo.git"],
        "",
    );
    let result = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "tests::inherited_git_environment_cannot_redirect_metadata",
        ])
        .env(CHILD, &dir.path)
        .env("GIT_DIR", "/not/this/repository")
        .env("GIT_WORK_TREE", "/not/this/worktree")
        .env("GIT_CONFIG_COUNT", "1")
        .env("GIT_CONFIG_KEY_0", "remote.origin.url")
        .env("GIT_CONFIG_VALUE_0", "https://gitlab.com/wrong")
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stdout)
    );
}

#[tokio::test]
async fn remote_collector_resolves_git_and_ss_fallback_ports() {
    use crate::command::MachineCommandRunner;
    let runner: MachineCommandRunner = Arc::new(|machine, name, args| {
        let machine = machine.map(str::to_owned);
        let name = name.to_owned();
        let args: Vec<String> = args.iter().map(|s| (*s).to_owned()).collect();
        Box::pin(async move {
            assert_eq!(machine.as_deref(), Some("vps"));
            let arg_refs: Vec<&str> = args.iter().map(String::as_str).collect();
            match (name.as_str(), arg_refs.as_slice()) {
                ("git", ["-C", "/srv/app", "rev-parse", "--show-toplevel"]) => out("/srv/app\n"),
                (
                    "git",
                    [
                        "-C",
                        "/srv/app",
                        "symbolic-ref",
                        "--quiet",
                        "--short",
                        "HEAD",
                    ],
                ) => out("main\n"),
                (
                    "git",
                    [
                        "-C",
                        "/srv/app",
                        "rev-list",
                        "--left-right",
                        "--count",
                        "HEAD...@{upstream}",
                    ],
                ) => out("2\t0\n"),
                ("git", ["-C", "/srv/app", "config", "--get", "remote.origin.url"]) => {
                    out("git@github.com:org/app.git\n")
                }
                ("ps", ["-axo", "pid=,ppid=,lstart="]) => out(PROCESSES),
                ("lsof", _) => Err(CommandError::Io(std::io::Error::new(
                    std::io::ErrorKind::NotFound,
                    "lsof missing",
                ))),
                ("ss", ["-tlnp"]) => out(
                    "State  Recv-Q Send-Q Local Address:Port Peer Address:Port Process\n\
                     LISTEN 0      128          0.0.0.0:5173      0.0.0.0:*     users:((\"vite\",pid=202,fd=12))\n\
                     LISTEN 0      128          0.0.0.0:9999      0.0.0.0:*     users:((\"other\",pid=999,fd=9))\n",
                ),
                other => panic!("unexpected remote cmd: {other:?}"),
            }
        })
    });
    let process_info: ProcessInfo = Arc::new(|_, pane| {
        Box::pin(async move { Ok((pane.terminal_id == "vps/t1").then_some(101)) })
    });
    let source = Source {
        target_id: 1,
        workspaces: vec![WorkspaceSource {
            id: "ws-remote".into(),
            path: "/srv/app".into(),
            machine: Some("vps".into()),
            panes: vec![PaneSource {
                id: "vps/t1".into(),
                terminal_id: "vps/t1".into(),
            }],
        }],
    };
    let pub_snap = crate::collector::collect_once_on(&source, &runner, &process_info).await;
    let info = &pub_snap.get("ws-remote").unwrap().info;
    assert_eq!(info.branch, "main");
    assert_eq!(info.ahead, 2);
    assert_eq!(info.remote, "github");
    assert_eq!(info.ports, vec![5173]);
    assert!(info.ports_known);
}
