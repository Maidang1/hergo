//! Bounded subprocess execution for local metadata commands.
//!
//! Every command runs with a two-second deadline, a stripped Git environment
//! and hard output limits, so a misbehaving `git`, `ps` or `lsof` can never
//! stall the collector or exhaust memory.

use std::future::Future;
use std::io;
use std::pin::Pin;
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncReadExt};
use tokio::process::Command;
use tokio::time::{Instant, sleep_until, timeout_at};

/// Largest stdout the collector accepts from one command.
pub const COMMAND_LIMIT: usize = 2 << 20;
/// Largest stderr inspected for the diagnostic flag.
const STDERR_LIMIT: usize = 64 << 10;
const COMMAND_TIMEOUT: Duration = Duration::from_millis(2_000);
/// How long output pipes may stay open after the process itself has exited.
const WAIT_DELAY: Duration = Duration::from_millis(100);

/// An owned, `Send` future, used so the collector stays object-safe over `dyn`.
pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// A shared, injectable command runner. Tests substitute canned output.
pub type CommandRunner = Arc<
    dyn Fn(&str, &[&str]) -> BoxFuture<'static, Result<CommandOutput, CommandError>> + Send + Sync,
>;

/// A machine-scoped command runner where `machine == None` runs locally and
/// `Some(name)` executes on a remote `herdr-core` machine (e.g. via `machine.exec`).
pub type MachineCommandRunner = Arc<
    dyn Fn(Option<&str>, &str, &[&str]) -> BoxFuture<'static, Result<CommandOutput, CommandError>>
        + Send
        + Sync,
>;

/// Wraps a local [`CommandRunner`] into a [`MachineCommandRunner`] that rejects remote targets.
pub fn local_machine_runner(run: CommandRunner) -> MachineCommandRunner {
    Arc::new(move |machine, name, args| {
        if machine.is_some() {
            Box::pin(async {
                Err(CommandError::Io(io::Error::new(
                    io::ErrorKind::Unsupported,
                    "remote machine execution requires a MachineCommandRunner",
                )))
            })
        } else {
            run(name, args)
        }
    })
}

/// What one command produced.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CommandOutput {
    pub data: Vec<u8>,
    /// Zero on success, the exit status otherwise, or -1 when the process was
    /// terminated by a signal or could not be run.
    pub code: i32,
    /// The command wrote to stderr, so its output cannot be fully trusted.
    pub diagnostic: bool,
}

/// Why a command did not succeed.
#[derive(Debug)]
pub enum CommandError {
    /// The process exited non-zero or was signaled; its bounded output is kept.
    Failed(CommandOutput),
    Io(io::Error),
    /// Output exceeded its limit.
    LimitExceeded,
    /// The process closed its output but kept running, or a pipe never closed.
    Stalled,
    TimedOut,
}

impl From<io::Error> for CommandError {
    fn from(value: io::Error) -> Self {
        Self::Io(value)
    }
}

/// The production runner: inherited environment minus `GIT_*`, bounded output.
pub fn default_runner() -> CommandRunner {
    Arc::new(run_command)
}

/// Runs one command with the default two-second deadline.
pub fn run_command(
    name: &str,
    args: &[&str],
) -> BoxFuture<'static, Result<CommandOutput, CommandError>> {
    run_command_within(name, args, COMMAND_TIMEOUT)
}

/// Runs one command with an explicit deadline.
pub fn run_command_within(
    name: &str,
    args: &[&str],
    budget: Duration,
) -> BoxFuture<'static, Result<CommandOutput, CommandError>> {
    let name = name.to_string();
    let args: Vec<String> = args.iter().map(|arg| arg.to_string()).collect();
    Box::pin(async move { execute(&name, &args, budget).await })
}

/// Builds the child environment: a terminal's inherited Git variables must not
/// redirect local metadata to the caller repository or inject overrides.
fn git_environment(command: &mut Command) {
    for (key, _) in std::env::vars_os() {
        if key.to_string_lossy().starts_with("GIT_") {
            command.env_remove(key);
        }
    }
    command
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("LC_ALL", "C");
}

fn hide_window(command: &mut Command) {
    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(windows))]
    {
        let _ = command;
    }
}

async fn read_bounded(
    mut reader: impl AsyncRead + Unpin,
    limit: usize,
) -> Result<Vec<u8>, CommandError> {
    let mut buffer = Vec::new();
    let mut chunk = [0u8; 16 * 1024];
    loop {
        let n = reader.read(&mut chunk).await?;
        if n == 0 {
            return Ok(buffer);
        }
        if buffer.len() + n > limit {
            return Err(CommandError::LimitExceeded);
        }
        buffer.extend_from_slice(&chunk[..n]);
    }
}

fn missing_pipe() -> CommandError {
    CommandError::Io(io::Error::new(
        io::ErrorKind::InvalidData,
        "command output is not captured",
    ))
}

async fn execute(
    name: &str,
    args: &[String],
    budget: Duration,
) -> Result<CommandOutput, CommandError> {
    let deadline = Instant::now() + budget;
    let mut command = Command::new(name);
    command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    git_environment(&mut command);
    hide_window(&mut command);

    let mut child = command.spawn()?;
    let stdout = child.stdout.take().ok_or_else(missing_pipe)?;
    let stderr = child.stderr.take().ok_or_else(missing_pipe)?;
    let stdout_read = read_bounded(stdout, COMMAND_LIMIT);
    let stderr_read = read_bounded(stderr, STDERR_LIMIT);

    // Both pipes are drained concurrently so a process writing a lot to one
    // can never block on the other. Once it has exited, lingering pipes get a
    // short grace period, mirroring Go's WaitDelay.
    let collected = timeout_at(deadline, async {
        tokio::pin!(stdout_read, stderr_read);
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        let mut stdout_done = false;
        let mut stderr_done = false;
        let mut exited_at: Option<Instant> = None;
        loop {
            if stdout_done && stderr_done {
                return Ok((stdout, stderr));
            }
            let pipe_deadline = exited_at.map(|at| at + WAIT_DELAY).unwrap_or(deadline);
            tokio::select! {
                _ = sleep_until(pipe_deadline), if exited_at.is_some() => {
                    return Err(CommandError::Stalled);
                }
                result = &mut stdout_read, if !stdout_done => {
                    stdout = result?;
                    stdout_done = true;
                }
                result = &mut stderr_read, if !stderr_done => {
                    stderr = result?;
                    stderr_done = true;
                }
                status = child.wait(), if exited_at.is_none() => {
                    status?;
                    exited_at = Some(Instant::now());
                }
            }
        }
    })
    .await;

    let (data, stderr) = match collected {
        Ok(Ok(captured)) => captured,
        Ok(Err(error)) => {
            let _ = child.kill().await;
            return Err(error);
        }
        Err(_) => {
            let _ = child.kill().await;
            return Err(CommandError::TimedOut);
        }
    };

    let status = match timeout_at(deadline, child.wait()).await {
        Ok(Ok(status)) => status,
        Ok(Err(error)) => return Err(error.into()),
        Err(_) => {
            let _ = child.kill().await;
            return Err(CommandError::TimedOut);
        }
    };
    finish(status, data, stderr)
}

fn finish(
    status: std::process::ExitStatus,
    data: Vec<u8>,
    stderr: Vec<u8>,
) -> Result<CommandOutput, CommandError> {
    let output = CommandOutput {
        data,
        code: status.code().unwrap_or(-1),
        diagnostic: !stderr.is_empty(),
    };
    if output.code == 0 {
        Ok(output)
    } else {
        Err(CommandError::Failed(output))
    }
}
