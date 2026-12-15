use crate::{Error, MAX_OUTPUT};
use std::{future::Future, path::Path, pin::Pin, process::Stdio, sync::Arc, time::Duration};
use tokio::{
    io::{AsyncRead, AsyncReadExt},
    process::Command,
    time::{Instant, sleep_until, timeout},
};

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;
pub type GitRunner =
    Arc<dyn Fn(String, Vec<String>) -> BoxFuture<'static, Result<Vec<u8>, Error>> + Send + Sync>;
pub type WorkingFileReader =
    Arc<dyn Fn(String, String) -> BoxFuture<'static, Result<WorkingFile, Error>> + Send + Sync>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WorkingFile {
    Text(Vec<u8>),
    Large,
    Other,
}

#[derive(Clone)]
pub struct GitBackend {
    pub is_remote: bool,
    pub run_git: GitRunner,
    pub read_working: WorkingFileReader,
}

impl GitBackend {
    #[must_use]
    pub fn local() -> Self {
        Self {
            is_remote: false,
            run_git: Arc::new(|root, args| {
                Box::pin(async move {
                    let arg_refs: Vec<&str> = args.iter().map(String::as_str).collect();
                    run(&root, &arg_refs).await
                })
            }),
            read_working: Arc::new(|root, path| {
                Box::pin(
                    async move { crate::git::read_local_working(&root, Path::new(&path)).await },
                )
            }),
        }
    }
}

async fn bounded(mut reader: impl AsyncRead + Unpin) -> Result<Vec<u8>, Error> {
    let mut bytes = Vec::new();
    let mut buffer = [0; 16 * 1024];
    loop {
        let size = reader.read(&mut buffer).await?;
        if size == 0 {
            return Ok(bytes);
        }
        if bytes.len() + size > MAX_OUTPUT {
            return Err(Error::OutputLimit);
        }
        bytes.extend_from_slice(&buffer[..size]);
    }
}

pub(crate) async fn run(root: &str, args: &[&str]) -> Result<Vec<u8>, Error> {
    timeout(Duration::from_secs(10), execute(root, args))
        .await
        .map_err(|_| Error::TimedOut)?
}
async fn execute(root: &str, args: &[&str]) -> Result<Vec<u8>, Error> {
    let mut command = Command::new("git");
    command.args([
        "--no-optional-locks",
        "--literal-pathspecs",
        "-c",
        "color.ui=false",
        "-c",
        "core.quotepath=false",
        "-c",
        "log.showSignature=false",
        "-C",
        root,
    ]);
    command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    for (key, _) in std::env::vars_os() {
        if key.to_string_lossy().starts_with("GIT_") {
            command.env_remove(key);
        }
    }
    command
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("LC_ALL", "C");
    #[cfg(windows)]
    command.creation_flags(0x0800_0000);
    let mut child = command.spawn().map_err(|err| {
        if err.kind() == std::io::ErrorKind::NotFound {
            Error::GitUnavailable
        } else {
            Error::Io(err)
        }
    })?;
    let stdout = child.stdout.take().ok_or(Error::InvalidOutput)?;
    let stderr = child.stderr.take().ok_or(Error::InvalidOutput)?;
    let stdout = bounded(stdout);
    let stderr = bounded(stderr);
    tokio::pin!(stdout, stderr);
    let mut data = None;
    let mut err_done = false;
    let mut status = None;
    let mut deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if data.is_some() && err_done && status.is_some() {
            break;
        }
        tokio::select! {
            result = &mut stdout, if data.is_none() => data = Some(result?),
            result = &mut stderr, if !err_done => { result?; err_done = true; }
            result = child.wait(), if status.is_none() => {
                status = Some(result?);
                deadline = Instant::now() + Duration::from_millis(100);
            }
            _ = sleep_until(deadline) => return Err(Error::TimedOut),
        }
    }
    let status = status.ok_or(Error::InvalidOutput)?;
    if !status.success() {
        return Err(Error::Git {
            command: args.first().unwrap_or(&"command").to_string(),
            code: status.code(),
        });
    }
    data.ok_or(Error::InvalidOutput)
}
