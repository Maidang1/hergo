use super::*;
use crate::{
    command::{CommandError, CommandOutput},
    tests::{PROCESSES, no_shell, out, source},
};
use std::sync::atomic::{AtomicUsize, Ordering};
use tokio::sync::Notify;

struct DropSignal(Arc<Notify>);
impl Drop for DropSignal {
    fn drop(&mut self) {
        self.0.notify_one();
    }
}
async fn signal(notify: &Notify) {
    timeout(Duration::from_secs(2), notify.notified())
        .await
        .expect("collector signal timed out");
}
async fn next(rx: &mut watch::Receiver<Option<Arc<Publication>>>) -> Arc<Publication> {
    timeout(Duration::from_secs(2), rx.changed())
        .await
        .expect("publication timed out")
        .unwrap();
    rx.borrow_and_update().clone().unwrap()
}
fn healthy_runner() -> CommandRunner {
    Arc::new(|name, args| {
        let result = if name == "ps" {
            out(PROCESSES)
        } else if name == "lsof" {
            out("")
        } else if args[2] == "symbolic-ref" {
            out("feature\n")
        } else {
            Err(CommandError::Failed(CommandOutput {
                code: 1,
                ..CommandOutput::default()
            }))
        };
        Box::pin(async move { result })
    })
}

/// A path that is absolute on every platform, so Git inspection really runs.
fn workspace_path(name: &str) -> String {
    std::env::temp_dir()
        .join(format!("herdr-collector-{name}"))
        .to_string_lossy()
        .into_owned()
}

#[tokio::test]
async fn latest_generation_drops_old_work_and_close_stops_delivery() {
    let entered = Arc::new(Notify::new());
    let canceled = Arc::new(Notify::new());
    let healthy = healthy_runner();
    let old = workspace_path("old");
    let run: CommandRunner = {
        let entered = entered.clone();
        let canceled = canceled.clone();
        let old = old.clone();
        Arc::new(move |name, args| {
            if name == "git" && args[1] == old {
                let (entered, canceled) = (entered.clone(), canceled.clone());
                Box::pin(async move {
                    let _drop = DropSignal(canceled);
                    entered.notify_one();
                    std::future::pending().await
                })
            } else {
                healthy(name, args)
            }
        })
    };
    let mut collector = Collector::with_runner(run, no_shell());
    let mut publications = collector.subscribe();
    let original = source(&old);
    collector.update_source(original.clone());
    signal(&entered).await;
    collector.update_source(original);
    assert_eq!(collector.generation(), 1);
    let mut latest = source(&workspace_path("new"));
    latest.target_id = 2;
    collector.update_source(latest);
    signal(&canceled).await;
    let publication = next(&mut publications).await;
    assert_eq!(publication.target_id, 2);
    assert_eq!(publication.entries["w"].info.branch, "feature");
    assert_eq!(collector.generation(), 2);
    collector.update_source(source(&old));
    signal(&entered).await;
    timeout(Duration::from_secs(1), collector.close())
        .await
        .unwrap();
    signal(&canceled).await;
    assert_eq!(collector.latest().unwrap().target_id, 2);
    collector.update_source(source(&workspace_path("ignored")));
    assert_eq!(collector.generation(), 3);
}

#[tokio::test]
async fn stale_snapshots_are_ignored_and_empty_sources_do_not_run_commands() {
    let calls = Arc::new(AtomicUsize::new(0));
    let run: CommandRunner = {
        let calls = calls.clone();
        Arc::new(move |_, _| {
            calls.fetch_add(1, Ordering::SeqCst);
            Box::pin(async { out("") })
        })
    };
    let mut collector = Collector::with_runner(run, no_shell());
    let mut rx = collector.subscribe();
    collector.update(&PublishedSnapshot {
        target_id: 9,
        ready: true,
        stale: true,
        ..PublishedSnapshot::default()
    });
    collector.update(&PublishedSnapshot {
        target_id: 9,
        ready: false,
        ..PublishedSnapshot::default()
    });
    assert_eq!(collector.generation(), 0);
    collector.update(&PublishedSnapshot {
        target_id: 9,
        ready: true,
        ..PublishedSnapshot::default()
    });
    let publication = next(&mut rx).await;
    assert_eq!(publication.target_id, 9);
    assert!(publication.entries.is_empty());
    assert_eq!(calls.load(Ordering::SeqCst), 0);
    collector.close().await;
}

#[tokio::test]
async fn collection_deadline_returns_partial_unknown_metadata_and_cancels_jobs() {
    let dropped = Arc::new(Notify::new());
    let run: CommandRunner = {
        let dropped = dropped.clone();
        Arc::new(move |_, _| {
            let dropped = dropped.clone();
            Box::pin(async move {
                let _guard = DropSignal(dropped);
                std::future::pending().await
            })
        })
    };
    assert_eq!(COLLECTION_TIMEOUT, Duration::from_secs(5));
    let blocked = workspace_path("blocked");
    let start = Instant::now();
    let publication = collect(
        &source(&blocked),
        &run,
        &no_shell(),
        &mut Cache::default(),
        Duration::from_millis(25),
    )
    .await;
    assert!(start.elapsed() < Duration::from_secs(1));
    signal(&dropped).await;
    let entry = &publication.entries["w"];
    assert_eq!(entry.info.path, blocked);
    assert!(!entry.info.git_known && !entry.info.ports_known && entry.info.branch.is_empty());
}

#[tokio::test]
async fn fingerprint_cache_tracks_sources_but_refreshes_metadata() {
    let mut cache = Cache::default();
    let first = source(&workspace_path("one"));
    let before = cache.prepare(&first);
    assert_eq!(before, cache.prepare(&first));
    let changed = cache.prepare(&source(&workspace_path("two")));
    assert_ne!(
        before.entries["w"].fingerprint,
        changed.entries["w"].fingerprint
    );
    cache.prepare(&Source {
        target_id: 2,
        workspaces: Vec::new(),
    });
    assert!(cache.fingerprints.is_empty());
    let calls = AtomicUsize::new(0);
    let healthy = healthy_runner();
    let run: CommandRunner = Arc::new(move |name, args| {
        if name == "git" && args[2] == "symbolic-ref" {
            let result = out(&format!("branch-{}", calls.fetch_add(1, Ordering::SeqCst)));
            Box::pin(async move { result })
        } else {
            healthy(name, args)
        }
    });
    let a = collect(&first, &run, &no_shell(), &mut cache, COLLECTION_TIMEOUT).await;
    let b = collect(&first, &run, &no_shell(), &mut cache, COLLECTION_TIMEOUT).await;
    assert_eq!(a.entries["w"].fingerprint, b.entries["w"].fingerprint);
    assert_ne!(a.entries["w"].info.branch, b.entries["w"].info.branch);
}

#[tokio::test]
async fn git_concurrency_is_bounded() {
    struct Active(Arc<AtomicUsize>);
    impl Drop for Active {
        fn drop(&mut self) {
            self.0.fetch_sub(1, Ordering::SeqCst);
        }
    }
    let active = Arc::new(AtomicUsize::new(0));
    let peak = Arc::new(AtomicUsize::new(0));
    let run: CommandRunner = {
        let active = active.clone();
        let peak = peak.clone();
        Arc::new(move |name, _| {
            let (active, peak, git) = (active.clone(), peak.clone(), name == "git");
            Box::pin(async move {
                if git {
                    let count = active.fetch_add(1, Ordering::SeqCst) + 1;
                    peak.fetch_max(count, Ordering::SeqCst);
                    let _guard = Active(active);
                    tokio::time::sleep(Duration::from_millis(2)).await;
                }
                out("")
            })
        })
    };
    let source = Source {
        target_id: 1,
        workspaces: (0..12)
            .map(|i| WorkspaceSource {
                id: i.to_string(),
                path: workspace_path("repo"),
                ..WorkspaceSource::default()
            })
            .collect(),
    };
    let publication = collect_once(&source, &run, &no_shell()).await;
    assert_eq!(publication.entries.len(), 12);
    assert!(peak.load(Ordering::SeqCst) <= GIT_CONCURRENCY);
    assert_eq!(peak.load(Ordering::SeqCst), GIT_CONCURRENCY);
    assert_eq!(active.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn unchanged_periodic_refresh_reuses_publication() {
    let mut collector = Collector::with_runner(healthy_runner(), no_shell());
    let mut receiver = collector.subscribe();
    collector.update_source(source(&workspace_path("repo")));
    let original = next(&mut receiver).await;
    // This crosses the real refresh interval and ensures an unchanged result
    // neither reallocates the public snapshot nor wakes a UI subscriber.
    assert!(
        timeout(
            REFRESH_INTERVAL + Duration::from_millis(150),
            receiver.changed()
        )
        .await
        .is_err()
    );
    assert!(Arc::ptr_eq(&original, &collector.latest().unwrap()));
    collector.close().await;
}
