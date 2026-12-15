use crate::{
    Entry, Info, Publication, PublishedSnapshot, Source, WorkspaceSource, build_source,
    command::{CommandRunner, MachineCommandRunner, default_runner, local_machine_runner},
    fingerprint,
    git::collect_git_on,
    process::{PortCollector, ProcessInfo},
};
use std::{collections::BTreeMap, sync::Arc, time::Duration};
use tokio::{
    sync::watch,
    task::{JoinHandle, JoinSet},
    time::{Instant, MissedTickBehavior, interval_at, timeout},
};

pub const COLLECTION_TIMEOUT: Duration = Duration::from_secs(5);
pub const REFRESH_INTERVAL: Duration = Duration::from_secs(5);
const GIT_CONCURRENCY: usize = 4;

#[derive(Clone, Default)]
struct Desired {
    source: Source,
    generation: u64,
    closed: bool,
}

/// A serial, cancellable background collector. Construct inside a Tokio runtime.
/// Publications are immutable snapshots; unchanged refreshes retain the same Arc
/// and do not wake subscribers. Dropping the collector cancels its worker.
pub struct Collector {
    desired: watch::Sender<Desired>,
    published: watch::Receiver<Option<Arc<Publication>>>,
    worker: Option<JoinHandle<()>>,
}
impl Collector {
    pub fn new(process_info: ProcessInfo) -> Self {
        Self::with_runner(default_runner(), process_info)
    }
    pub fn with_runner(run: CommandRunner, process_info: ProcessInfo) -> Self {
        Self::with_machine_runner(local_machine_runner(run), process_info)
    }
    pub fn with_machine_runner(run: MachineCommandRunner, process_info: ProcessInfo) -> Self {
        let (desired, receiver) = watch::channel(Desired::default());
        let (sender, published) = watch::channel(None);
        let worker = tokio::spawn(work(receiver, sender, run, process_info));
        Self {
            desired,
            published,
            worker: Some(worker),
        }
    }
    /// Ignores connecting and stale snapshots, preserving the last fresh source.
    pub fn update(&self, snapshot: &PublishedSnapshot) {
        if snapshot.ready && !snapshot.stale {
            self.update_source(build_source(snapshot));
        }
    }
    pub fn update_source(&self, source: Source) {
        self.desired.send_if_modified(|desired| {
            if desired.closed || desired.source == source {
                return false;
            }
            desired.source = source;
            desired.generation = desired.generation.wrapping_add(1);
            true
        });
    }
    pub fn generation(&self) -> u64 {
        self.desired.borrow().generation
    }
    pub fn subscribe(&self) -> watch::Receiver<Option<Arc<Publication>>> {
        self.published.clone()
    }
    pub fn latest(&self) -> Option<Arc<Publication>> {
        self.published.borrow().clone()
    }
    /// Cancels current commands and waits until no more publications can occur.
    pub async fn close(&mut self) {
        self.desired.send_modify(|desired| desired.closed = true);
        if let Some(worker) = self.worker.take() {
            let _ = worker.await;
        }
    }
}
impl Drop for Collector {
    fn drop(&mut self) {
        if let Some(worker) = self.worker.take() {
            worker.abort();
        }
    }
}

#[derive(Default)]
struct Cache {
    fingerprints: BTreeMap<String, (WorkspaceSource, String)>,
    ports: PortCollector,
}
impl Cache {
    fn prepare(&mut self, source: &Source) -> Publication {
        let mut fingerprints = BTreeMap::new();
        let mut entries = BTreeMap::new();
        for workspace in &source.workspaces {
            let digest = self
                .fingerprints
                .get(&workspace.id)
                .filter(|(old, _)| old == workspace)
                .map(|(_, digest)| digest.clone())
                .unwrap_or_else(|| fingerprint(workspace));
            entries.insert(
                workspace.id.clone(),
                Entry {
                    fingerprint: digest.clone(),
                    info: Info {
                        path: workspace.path.clone(),
                        remote: "none".into(),
                        ..Info::default()
                    },
                },
            );
            fingerprints.insert(workspace.id.clone(), (workspace.clone(), digest));
        }
        self.fingerprints = fingerprints;
        Publication {
            target_id: source.target_id,
            entries,
        }
    }
}

async fn work(
    mut desired: watch::Receiver<Desired>,
    published: watch::Sender<Option<Arc<Publication>>>,
    run: MachineCommandRunner,
    process_info: ProcessInfo,
) {
    let mut tick = interval_at(Instant::now() + REFRESH_INTERVAL, REFRESH_INTERVAL);
    tick.set_missed_tick_behavior(MissedTickBehavior::Skip);
    let mut cache = Cache::default();
    let mut pending = false;
    loop {
        if !pending {
            tokio::select! {
                biased;
                changed = desired.changed() => { if changed.is_err() { break; } }
                _ = tick.tick() => {}
            }
        }
        pending = false;
        let job = desired.borrow_and_update().clone();
        if job.closed {
            break;
        }
        if job.source.target_id == 0 {
            continue;
        }
        let publication = tokio::select! {
            biased;
            changed = desired.changed() => {
                if changed.is_err() { break; }
                pending = true;
                continue;
            }
            publication = collect_with_machine(&job.source, &run, &process_info, &mut cache, COLLECTION_TIMEOUT) => publication,
        };
        // Hold the source read lock across publishing so an update cannot race
        // the generation check and admit a result from an obsolete source.
        let current = desired.borrow();
        if current.closed || current.generation != job.generation {
            pending = true;
            continue;
        }
        published.send_if_modified(|previous| {
            if previous.as_deref() == Some(&publication) {
                return false;
            }
            *previous = Some(Arc::new(publication));
            true
        });
    }
}

/// One bounded collection, useful when a caller already owns a refresh loop.
/// Cancellation is ordinary future cancellation: dropping it kills its children.
pub async fn collect_once(
    source: &Source,
    run: &CommandRunner,
    process_info: &ProcessInfo,
) -> Publication {
    collect_once_on(source, &local_machine_runner(run.clone()), process_info).await
}

pub async fn collect_once_on(
    source: &Source,
    run: &MachineCommandRunner,
    process_info: &ProcessInfo,
) -> Publication {
    collect_with_machine(
        source,
        run,
        process_info,
        &mut Cache::default(),
        COLLECTION_TIMEOUT,
    )
    .await
}
#[cfg(test)]
async fn collect(
    source: &Source,
    run: &CommandRunner,
    process_info: &ProcessInfo,
    cache: &mut Cache,
    budget: Duration,
) -> Publication {
    collect_with_machine(
        source,
        &local_machine_runner(run.clone()),
        process_info,
        cache,
        budget,
    )
    .await
}

async fn collect_with_machine(
    source: &Source,
    run: &MachineCommandRunner,
    process_info: &ProcessInfo,
    cache: &mut Cache,
    budget: Duration,
) -> Publication {
    let mut publication = cache.prepare(source);
    if source.workspaces.is_empty() {
        cache.ports.clear();
        return publication;
    }
    let _ = timeout(budget, async {
        let mut jobs = JoinSet::new();
        let mut workspaces = source.workspaces.iter();
        loop {
            while jobs.len() < GIT_CONCURRENCY {
                let Some(workspace) = workspaces.next() else {
                    break;
                };
                let (id, machine, path, run) = (
                    workspace.id.clone(),
                    workspace.machine.clone(),
                    workspace.path.clone(),
                    run.clone(),
                );
                jobs.spawn(
                    async move { (id, collect_git_on(machine.as_deref(), &path, &run).await) },
                );
            }
            match jobs.join_next().await {
                Some(Ok((id, info))) => {
                    if let Some(entry) = publication.entries.get_mut(&id) {
                        entry.info = info;
                    }
                }
                Some(Err(_)) => {}
                None => break,
            }
        }
        let roots = publication
            .entries
            .iter()
            .map(|(id, entry)| (id.clone(), entry.info.repo_root.clone()))
            .collect();
        let (ports, known) = cache
            .ports
            .collect_on(source, &roots, run, process_info)
            .await;
        for (id, entry) in &mut publication.entries {
            entry.info.ports = ports.get(id).cloned().unwrap_or_default();
            entry.info.ports_known = known.get(id).copied().unwrap_or(false);
        }
    })
    .await;
    publication
}

#[cfg(test)]
#[path = "collector_tests.rs"]
mod tests;
