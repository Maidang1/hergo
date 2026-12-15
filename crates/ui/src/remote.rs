//! Adapters bridging `herdr-core` (`CoreClient`) to `herdr-git-diff` and `herdr-sidebar-info`.

use std::collections::BTreeMap;
use std::io;
use std::sync::{Arc, RwLock};

use herdr_core_client::{CoreClient, ExecParams};
use herdr_git_diff::{Error as DiffError, GitBackend, MAX_OUTPUT, MAX_TEXT, WorkingFile};
use herdr_sidebar_info::ProcessInfo;
use herdr_sidebar_info::command::{CommandError, CommandOutput, MachineCommandRunner, run_command};

/// Builds a [`GitBackend`] executing `git` and `file.read` on a remote `herdr-core` machine.
pub fn core_git_backend(client: Arc<CoreClient>, machine: String) -> GitBackend {
    let git_client = Arc::clone(&client);
    let git_machine = machine.clone();
    let file_client = client;
    let file_machine = machine;

    GitBackend {
        is_remote: true,
        run_git: Arc::new(move |root, args| {
            let client = Arc::clone(&git_client);
            let machine = git_machine.clone();
            Box::pin(async move {
                let mut argv = vec![
                    "git".to_owned(),
                    "--no-optional-locks".to_owned(),
                    "--literal-pathspecs".to_owned(),
                    "-c".to_owned(),
                    "color.ui=false".to_owned(),
                    "-c".to_owned(),
                    "core.quotepath=false".to_owned(),
                    "-c".to_owned(),
                    "log.showSignature=false".to_owned(),
                    "-C".to_owned(),
                    root,
                ];
                let cmd_name = args.first().cloned().unwrap_or_else(|| "git".to_owned());
                argv.extend(args);
                let mut env = BTreeMap::new();
                env.insert("GIT_OPTIONAL_LOCKS".to_owned(), "0".to_owned());
                env.insert("GIT_TERMINAL_PROMPT".to_owned(), "0".to_owned());
                env.insert("LC_ALL".to_owned(), "C".to_owned());

                let res = client
                    .machine_exec_params(&ExecParams {
                        on: Some(machine),
                        argv,
                        line: None,
                        cwd: None,
                        env,
                        input: None,
                        timeout: Some(10.0),
                    })
                    .await
                    .map_err(|err| DiffError::Io(io::Error::other(err.to_string())))?;

                if res.timed_out {
                    return Err(DiffError::TimedOut);
                }
                let stdout = res.stdout_bytes().map_err(|_| DiffError::InvalidOutput)?;
                if res.truncated || stdout.len() > MAX_OUTPUT {
                    return Err(DiffError::OutputLimit);
                }
                if res.code != Some(0) {
                    return Err(DiffError::Git {
                        command: cmd_name,
                        code: res.code,
                    });
                }
                Ok(stdout)
            })
        }),
        read_working: Arc::new(move |root, path| {
            let client = Arc::clone(&file_client);
            let machine = file_machine.clone();
            Box::pin(async move {
                match client
                    .file_read(&path, Some(&machine), Some(&root), None, None)
                    .await
                {
                    Ok(read_res) => {
                        if read_res.text.len() > MAX_TEXT {
                            Ok(WorkingFile::Large)
                        } else {
                            Ok(WorkingFile::Text(read_res.text.into_bytes()))
                        }
                    }
                    Err(err) => {
                        let msg = err.to_string().to_ascii_lowercase();
                        if msg.contains("utf-8") || msg.contains("binary") {
                            // NUL byte signals `git-diff` to render the binary-file notice.
                            Ok(WorkingFile::Text(vec![0]))
                        } else if msg.contains("too large") || msg.contains("exceeds") {
                            Ok(WorkingFile::Large)
                        } else if msg.contains("not_found") || msg.contains("no such file") {
                            Err(DiffError::Io(io::Error::new(
                                io::ErrorKind::NotFound,
                                err.to_string(),
                            )))
                        } else {
                            Ok(WorkingFile::Other)
                        }
                    }
                }
            })
        }),
    }
}

/// Builds a [`MachineCommandRunner`] that uses local processes when `machine == None`
/// and `CoreClient::machine_exec_params` when `machine == Some(...)`.
pub fn core_sidebar_runner(
    client_slot: Arc<RwLock<Option<Arc<CoreClient>>>>,
) -> MachineCommandRunner {
    Arc::new(move |machine, name, args| {
        let Some(machine) = machine.map(str::to_owned) else {
            return run_command(name, args);
        };
        let slot = Arc::clone(&client_slot);
        let name = name.to_owned();
        let owned_args: Vec<String> = args.iter().map(|s| (*s).to_owned()).collect();
        Box::pin(async move {
            let client = slot.read().ok().and_then(|g| g.clone()).ok_or_else(|| {
                CommandError::Io(io::Error::new(
                    io::ErrorKind::NotConnected,
                    "core client unavailable",
                ))
            })?;
            let mut argv = Vec::with_capacity(1 + owned_args.len());
            argv.push(name);
            argv.extend(owned_args);
            let mut env = BTreeMap::new();
            env.insert("GIT_OPTIONAL_LOCKS".to_owned(), "0".to_owned());
            env.insert("GIT_TERMINAL_PROMPT".to_owned(), "0".to_owned());
            env.insert("LC_ALL".to_owned(), "C".to_owned());

            let res = client
                .machine_exec_params(&ExecParams {
                    on: Some(machine),
                    argv,
                    line: None,
                    cwd: None,
                    env,
                    input: None,
                    timeout: Some(3.0),
                })
                .await
                .map_err(|err| CommandError::Io(io::Error::other(err.to_string())))?;

            if res.timed_out {
                return Err(CommandError::TimedOut);
            }
            if res.truncated {
                return Err(CommandError::LimitExceeded);
            }
            let data = res.stdout_bytes().unwrap_or_default();
            let stderr = res.stderr_bytes().unwrap_or_default();
            let output = CommandOutput {
                data,
                code: res.code.unwrap_or(-1),
                diagnostic: !stderr.is_empty(),
            };
            if output.code == 0 {
                Ok(output)
            } else {
                Err(CommandError::Failed(output))
            }
        })
    })
}

/// Builds a [`ProcessInfo`] adapter backed by the latest `TerminalSnapshot` PID map.
pub fn snapshot_process_info(pids_slot: Arc<RwLock<BTreeMap<String, u32>>>) -> ProcessInfo {
    Arc::new(move |_target, pane| {
        let slot = Arc::clone(&pids_slot);
        Box::pin(async move {
            let pid = slot
                .read()
                .ok()
                .and_then(|map| map.get(&pane.terminal_id).copied())
                .filter(|&pid| pid > 0);
            Ok(pid)
        })
    })
}
