//! Process identity is checked across two snapshots before attributing sockets.
#[cfg(test)]
use crate::command::{CommandRunner, local_machine_runner};
use crate::{
    PaneSource, Source,
    command::{BoxFuture, CommandError, CommandOutput, MachineCommandRunner},
    directories::{workspace_directories, workspace_for_directory},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
    sync::Arc,
    time::Duration,
};
use tokio::time::{Instant, timeout};

/// Adapter to the session's `pane.process_info` RPC. The adapter must validate
/// the returned pane id. `None` means the pane has no shell; errors mean unknown.
pub type ProcessInfo =
    Arc<dyn Fn(u64, PaneSource) -> BoxFuture<'static, io::Result<Option<u32>>> + Send + Sync>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Process {
    parent: u32,
    birth: String,
}
type Processes = BTreeMap<u32, Process>;
type Ports = BTreeMap<String, Vec<u16>>;
type Known = BTreeMap<String, bool>;
type RootKey = (u64, String, String);
#[derive(Clone)]
struct ShellRoot {
    pid: u32,
    identity: Option<Process>,
    known: bool,
    expires: Instant,
}
#[derive(Default)]
pub(crate) struct PortCollector {
    roots: BTreeMap<RootKey, ShellRoot>,
}

fn invalid() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "invalid process metadata")
}
fn text(data: &[u8]) -> io::Result<&str> {
    std::str::from_utf8(data).map_err(|_| invalid())
}
fn pid(value: &str) -> io::Result<u32> {
    value
        .parse::<u32>()
        .ok()
        .filter(|n| *n > 0)
        .ok_or_else(invalid)
}

pub(crate) fn parse_processes(data: &[u8]) -> io::Result<Processes> {
    let mut processes = BTreeMap::new();
    for line in text(data)?.lines().filter(|s| !s.trim().is_empty()) {
        let fields: Vec<_> = line.split_whitespace().collect();
        if fields.len() != 7 {
            return Err(invalid());
        }
        let identity = Process {
            parent: fields[1].parse().map_err(|_| invalid())?,
            birth: fields[2..].join(" "),
        };
        if processes.insert(pid(fields[0])?, identity).is_some() {
            return Err(invalid());
        }
    }
    Ok(processes)
}
pub(crate) fn parse_listeners(data: &[u8]) -> io::Result<BTreeMap<u32, Vec<u16>>> {
    let mut listeners = BTreeMap::<u32, Vec<u16>>::new();
    let mut current = None;
    for line in text(data)?.lines().filter(|s| !s.is_empty()) {
        match line.as_bytes()[0] {
            b'p' => current = Some(pid(&line[1..])?),
            b'n' => {
                let current = current.ok_or_else(invalid)?;
                let (_, port) = line.rsplit_once(':').ok_or_else(invalid)?;
                let port = port
                    .parse::<u16>()
                    .ok()
                    .filter(|n| *n > 0)
                    .ok_or_else(invalid)?;
                listeners.entry(current).or_default().push(port);
            }
            _ => {}
        }
    }
    Ok(listeners)
}
fn parse_working_directories(data: &[u8]) -> io::Result<BTreeMap<u32, String>> {
    let mut paths = BTreeMap::new();
    let mut current = None;
    for line in text(data)?.lines().filter(|s| !s.is_empty()) {
        match line.as_bytes()[0] {
            b'p' => current = Some(pid(&line[1..])?),
            b'n' => {
                let pid = current.ok_or_else(invalid)?;
                let path = &line[1..];
                if !std::path::Path::new(path).is_absolute() || path.contains('\0') {
                    return Err(invalid());
                }
                if let Some(previous) = paths.insert(pid, path.to_string())
                    && previous != path
                {
                    return Err(invalid());
                }
            }
            _ => {}
        }
    }
    Ok(paths)
}
pub(crate) fn parse_ss_listeners(data: &[u8]) -> BTreeMap<u32, Vec<u16>> {
    let mut listeners = BTreeMap::<u32, Vec<u16>>::new();
    let Ok(raw) = std::str::from_utf8(data) else {
        return listeners;
    };
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with("State") || trimmed.starts_with("Netid") {
            continue;
        }
        let pids = extract_ss_pids(trimmed);
        if pids.is_empty() {
            continue;
        }
        let fields: Vec<&str> = trimmed.split_whitespace().collect();
        // `ss -tlnp` columns: State Recv-Q Send-Q Local Address:Port Peer Address:Port Process
        // Or with -H: still State Recv-Q Send-Q Local Peer Process
        let port = fields
            .get(3)
            .and_then(|addr| addr.rsplit_once(':'))
            .and_then(|(_, p)| p.parse::<u16>().ok())
            .filter(|&p| p > 0);
        if let Some(port) = port {
            for pid in pids {
                listeners.entry(pid).or_default().push(port);
            }
        }
    }
    listeners
}

fn extract_ss_pids(line: &str) -> Vec<u32> {
    line.split("pid=")
        .skip(1)
        .filter_map(|rest| {
            let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
            digits.parse::<u32>().ok().filter(|&n| n > 0)
        })
        .collect()
}

pub(crate) fn descends_from(mut pid: u32, root: u32, processes: &Processes) -> bool {
    let mut seen = BTreeSet::new();
    while pid > 0 && seen.insert(pid) {
        if pid == root {
            return true;
        }
        let Some(process) = processes.get(&pid) else {
            return false;
        };
        pid = process.parent;
    }
    false
}
pub(crate) fn stable_ancestry(
    mut pid: u32,
    root: u32,
    before: &Processes,
    after: &Processes,
) -> bool {
    let mut seen = BTreeSet::new();
    while pid > 0 && seen.insert(pid) {
        let Some(process) = before.get(&pid) else {
            return false;
        };
        if after.get(&pid) != Some(process) {
            return false;
        }
        if pid == root {
            return true;
        }
        pid = process.parent;
    }
    false
}
fn output(result: Result<CommandOutput, CommandError>) -> (CommandOutput, bool) {
    match result {
        Ok(out) => {
            let complete = out.code == 0 && !out.diagnostic;
            (out, complete)
        }
        Err(CommandError::Failed(out)) => (out, false),
        Err(_) => (
            CommandOutput {
                code: -1,
                ..CommandOutput::default()
            },
            false,
        ),
    }
}
impl PortCollector {
    pub fn clear(&mut self) {
        self.roots.clear();
    }
    async fn resolve_root(
        &mut self,
        target: u64,
        pane: &PaneSource,
        processes: &Processes,
        info: &ProcessInfo,
    ) -> (u32, bool) {
        let key = (target, pane.id.clone(), pane.terminal_id.clone());
        let old = self.roots.get(&key).cloned();
        let now = Instant::now();
        if let Some(old) = &old
            && now < old.expires
            && (old.pid == 0 || processes.get(&old.pid) == old.identity.as_ref())
        {
            return (if old.known { old.pid } else { 0 }, old.known);
        }
        let got = timeout(Duration::from_secs(1), info(target, pane.clone())).await;
        let pid = match got {
            Ok(Ok(pid)) => pid.unwrap_or(0),
            _ => {
                self.roots.insert(
                    key,
                    ShellRoot {
                        known: false,
                        expires: now + Duration::from_secs(5),
                        ..old.unwrap_or(ShellRoot {
                            pid: 0,
                            identity: None,
                            known: false,
                            expires: now,
                        })
                    },
                );
                return (0, false);
            }
        };
        let identity = processes.get(&pid).cloned();
        if pid > 0 && identity.is_none() {
            return (0, false);
        }
        if let Some(old) = old
            && old.pid == pid
            && old.identity.is_some()
            && old.identity != identity
        {
            self.roots.insert(
                key,
                ShellRoot {
                    known: false,
                    expires: now + Duration::from_secs(5),
                    ..old
                },
            );
            return (0, false);
        }
        self.roots.insert(
            key,
            ShellRoot {
                pid,
                identity,
                known: true,
                expires: now + Duration::from_secs(if pid == 0 { 5 } else { 30 }),
            },
        );
        (pid, true)
    }
    #[cfg(test)]
    pub async fn collect(
        &mut self,
        source: &Source,
        repo_roots: &BTreeMap<String, String>,
        run: &CommandRunner,
        info: &ProcessInfo,
    ) -> (Ports, Known) {
        self.collect_on(source, repo_roots, &local_machine_runner(run.clone()), info)
            .await
    }

    pub async fn collect_on(
        &mut self,
        source: &Source,
        repo_roots: &BTreeMap<String, String>,
        run: &MachineCommandRunner,
        info: &ProcessInfo,
    ) -> (Ports, Known) {
        let active: BTreeSet<_> = source
            .workspaces
            .iter()
            .flat_map(|w| {
                w.panes
                    .iter()
                    .map(|p| (source.target_id, p.id.clone(), p.terminal_id.clone()))
            })
            .collect();
        self.roots.retain(|key, _| active.contains(key));

        let mut by_machine: BTreeMap<Option<String>, Vec<crate::WorkspaceSource>> = BTreeMap::new();
        for w in &source.workspaces {
            by_machine
                .entry(w.machine.clone())
                .or_default()
                .push(w.clone());
        }

        let mut ports = Ports::new();
        let mut known = Known::new();
        for (machine, workspaces) in by_machine {
            let group_source = Source {
                target_id: source.target_id,
                workspaces,
            };
            let (m_ports, m_known) = self
                .collect_machine_group(machine.as_deref(), &group_source, repo_roots, run, info)
                .await;
            ports.extend(m_ports);
            known.extend(m_known);
        }
        (ports, known)
    }

    async fn collect_machine_group(
        &mut self,
        machine: Option<&str>,
        source: &Source,
        repo_roots: &BTreeMap<String, String>,
        run: &MachineCommandRunner,
        info: &ProcessInfo,
    ) -> (Ports, Known) {
        let mut ports = Ports::new();
        let mut known = Known::new();
        let (out, complete) = output(run(machine, "ps", &["-axo", "pid=,ppid=,lstart="]).await);
        let Ok(before) = parse_processes(&out.data) else {
            return (ports, known);
        };
        if !complete {
            return (ports, known);
        }
        let mut roots = BTreeMap::<String, Vec<u32>>::new();
        for w in &source.workspaces {
            known.insert(w.id.clone(), true);
            for pane in &w.panes {
                let (pid, ok) = self
                    .resolve_root(source.target_id, pane, &before, info)
                    .await;
                if !ok {
                    known.insert(w.id.clone(), false);
                }
                if pid > 0 && ok {
                    roots.entry(w.id.clone()).or_default().push(pid);
                }
            }
        }
        let (out, complete) = output(
            run(
                machine,
                "lsof",
                &["-nP", "-a", "-iTCP", "-sTCP:LISTEN", "-Fpn"],
            )
            .await,
        );
        let listeners_complete =
            complete || (out.code == 1 && !out.diagnostic && out.data.is_empty());
        let (listeners, listeners_complete) = if !listeners_complete && out.data.is_empty() {
            if machine.is_some() {
                let (ss_out, ss_ok) = output(run(machine, "ss", &["-tlnp"]).await);
                if ss_ok || !ss_out.data.is_empty() {
                    (parse_ss_listeners(&ss_out.data), ss_ok)
                } else {
                    return (ports, Known::new());
                }
            } else {
                return (ports, Known::new());
            }
        } else {
            let Ok(parsed) = parse_listeners(&out.data) else {
                return (ports, Known::new());
            };
            (parsed, listeners_complete)
        };
        let (cwds, cwd_known) = if listeners.is_empty() || machine.is_some() {
            (BTreeMap::new(), true)
        } else if listeners.len() > 4096 {
            (BTreeMap::new(), false)
        } else {
            let pids = listeners
                .keys()
                .map(u32::to_string)
                .collect::<Vec<_>>()
                .join(",");
            let (out, complete) =
                output(run(machine, "lsof", &["-a", "-p", &pids, "-d", "cwd", "-Fpn"]).await);
            match parse_working_directories(&out.data) {
                Ok(paths) => {
                    let all = listeners.keys().all(|pid| paths.contains_key(pid));
                    (paths, complete && all)
                }
                Err(_) => (BTreeMap::new(), false),
            }
        };
        let (out, complete) = output(run(machine, "ps", &["-axo", "pid=,ppid=,lstart="]).await);
        if !complete {
            return (ports, Known::new());
        }
        let Ok(after) = parse_processes(&out.data) else {
            return (ports, Known::new());
        };
        for w in &source.workspaces {
            let values = ports.entry(w.id.clone()).or_default();
            for &root in roots.get(&w.id).into_iter().flatten() {
                if before.get(&root) != after.get(&root) {
                    known.insert(w.id.clone(), false);
                    continue;
                }
                for (&pid, listened) in &listeners {
                    if !descends_from(pid, root, &before) && !descends_from(pid, root, &after) {
                        continue;
                    }
                    if !stable_ancestry(pid, root, &before, &after) {
                        known.insert(w.id.clone(), false);
                        continue;
                    }
                    values.extend(listened);
                }
            }
        }
        if machine.is_none() {
            let candidates = workspace_directories(source, repo_roots).await;
            for (&pid, values) in &listeners {
                let owned = roots.values().flatten().any(|&root| {
                    descends_from(pid, root, &before) || descends_from(pid, root, &after)
                });
                if owned || !before.contains_key(&pid) || before.get(&pid) != after.get(&pid) {
                    continue;
                }
                if let Some(cwd) = cwds.get(&pid)
                    && let Some(id) = workspace_for_directory(cwd, &candidates).await
                {
                    ports.entry(id).or_default().extend(values);
                }
            }
        }
        for w in &source.workspaces {
            if !cwd_known || !listeners_complete {
                known.insert(w.id.clone(), false);
            }
            let ports = ports.entry(w.id.clone()).or_default();
            ports.sort_unstable();
            ports.dedup();
        }
        (ports, known)
    }
}
