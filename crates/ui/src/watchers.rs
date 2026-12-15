//! Active `terminal.wait` background watchers cancellable from the UI.

use std::collections::BTreeMap;
use tokio::sync::oneshot;

/// Serializable summary of an active `terminal.wait` watcher for UI rendering.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WatcherSummary {
    pub id: String,
    pub address: String,
    pub label: String,
}

/// Tracks active `terminal.wait` watchers and their oneshot cancellation handles.
#[derive(Default)]
pub struct WatcherManager {
    entries: BTreeMap<String, (WatcherSummary, oneshot::Sender<()>)>,
    next_id: u64,
}

impl WatcherManager {
    pub fn insert(&mut self, address: String, label: String) -> (String, oneshot::Receiver<()>) {
        self.next_id += 1;
        let id = format!("watch-{}", self.next_id);
        let (tx, rx) = oneshot::channel();
        self.entries.insert(
            id.clone(),
            (
                WatcherSummary {
                    id: id.clone(),
                    address,
                    label,
                },
                tx,
            ),
        );
        (id, rx)
    }

    pub fn remove(&mut self, id: &str) -> Option<WatcherSummary> {
        self.entries.remove(id).map(|(summary, _)| summary)
    }

    pub fn cancel(&mut self, id: &str) -> bool {
        if let Some((_, tx)) = self.entries.remove(id) {
            let _ = tx.send(());
            true
        } else {
            false
        }
    }

    pub fn cancel_all(&mut self) {
        let old = std::mem::take(&mut self.entries);
        for (_, (_, tx)) in old {
            let _ = tx.send(());
        }
    }

    #[must_use]
    pub fn list(&self) -> Vec<WatcherSummary> {
        self.entries.values().map(|(s, _)| s.clone()).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn insert_list_cancel_and_cancel_all_work() {
        let mut mgr = WatcherManager::default();
        let (id1, rx1) = mgr.insert("t1".into(), "output: ready".into());
        let (id2, _rx2) = mgr.insert("t2".into(), "until idle".into());
        assert_eq!(mgr.list().len(), 2);
        assert!(mgr.cancel(&id1));
        assert!(rx1.blocking_recv().is_ok());
        assert_eq!(mgr.list().len(), 1);
        assert_eq!(mgr.list()[0].id, id2);
        mgr.cancel_all();
        assert!(mgr.list().is_empty());
    }
}
