//! Tokio runtime bridge and `herdr-core` (`hc`) connection supervisor with
//! monotonic connection epochs and backoff reconnects.

use std::sync::Arc;
use std::time::Duration;

use herdr_core_client::{ConnectionEpochs, CoreClient, CoreTarget, SubscriptionMessage};
use serde_json::Value;
use tokio::sync::mpsc;
use tracing::{info, warn};

/// Events pushed from the background supervisor to UI windows.
#[derive(Clone)]
pub enum SupervisorEvent {
    Connecting,
    Connected {
        epoch: u64,
        client: Arc<CoreClient>,
        version: String,
        snapshot_value: Value,
    },
    SubscriptionEvent(SubscriptionMessage),
    Disconnected {
        epoch: u64,
        reason: String,
    },
}

/// Live connection lifecycle commands handled by the supervisor loop.
enum SupervisorCommand {
    Reconnect,
    SwitchTarget(CoreTarget),
}

/// Long-lived handle owned by `herdr-ui` to trigger manual reconnects or switch core targets.
#[derive(Clone)]
pub struct CoreSupervisor {
    cmd_tx: mpsc::UnboundedSender<SupervisorCommand>,
}

impl CoreSupervisor {
    /// Starts the background supervisor loop on `runtime` and returns the handle
    /// plus an unbounded receiver of [`SupervisorEvent`]s.
    #[must_use]
    pub fn spawn(
        runtime: &tokio::runtime::Handle,
        target: CoreTarget,
    ) -> (Self, mpsc::UnboundedReceiver<SupervisorEvent>) {
        let epochs = ConnectionEpochs::default();
        let (event_tx, event_rx) = mpsc::unbounded_channel();
        let (cmd_tx, mut cmd_rx) = mpsc::unbounded_channel();

        let supervisor = Self { cmd_tx };

        runtime.spawn(async move {
            let mut target = target;
            let mut backoff = Duration::from_millis(250);
            loop {
                while let Ok(cmd) = cmd_rx.try_recv() {
                    if let SupervisorCommand::SwitchTarget(next) = cmd {
                        target = next;
                        backoff = Duration::from_millis(250);
                    }
                }
                let _ = event_tx.send(SupervisorEvent::Connecting);

                let epoch = epochs.next_epoch();
                match CoreClient::connect(&target, epoch).await {
                    Ok(client) => {
                        let client = Arc::new(client);
                        backoff = Duration::from_millis(250);
                        match client.events_subscribe_with(None, None, &[], None).await {
                            Ok(sub_result) => {
                                let version = client.hello_info().version.clone();
                                info!(
                                    epoch,
                                    version = %version,
                                    terminals = sub_result.terminals.len(),
                                    channel = ?sub_result.channel,
                                    "connected to herdr-core"
                                );
                                let snapshot_value =
                                    serde_json::to_value(&sub_result).unwrap_or(Value::Null);
                                let _ = event_tx.send(SupervisorEvent::Connected {
                                    epoch,
                                    client: Arc::clone(&client),
                                    version,
                                    snapshot_value,
                                });

                                let mut sub_rx = client.take_events_receiver().await;
                                let mut closed_rx = client.closed_watch();

                                loop {
                                    tokio::select! {
                                        Some(msg) = async {
                                            match sub_rx.as_mut() {
                                                Some(rx) => rx.recv().await,
                                                None => std::future::pending().await,
                                            }
                                        } => {
                                            let _ = event_tx.send(SupervisorEvent::SubscriptionEvent(msg));
                                        }
                                        _ = closed_rx.changed() => {
                                            if *closed_rx.borrow() {
                                                break;
                                            }
                                        }
                                        Some(cmd) = cmd_rx.recv() => {
                                            if let SupervisorCommand::SwitchTarget(next) = cmd {
                                                target = next;
                                                backoff = Duration::from_millis(250);
                                            }
                                            break;
                                        }
                                    }
                                }

                                warn!(epoch, "herdr-core connection closed");
                                let _ = event_tx.send(SupervisorEvent::Disconnected {
                                    epoch,
                                    reason: "core connection closed".to_owned(),
                                });
                            }
                            Err(err) => {
                                warn!(epoch, %err, "events.subscribe failed");
                                let _ = event_tx.send(SupervisorEvent::Disconnected {
                                    epoch,
                                    reason: format!("events.subscribe failed: {err}"),
                                });
                            }
                        }
                    }
                    Err(err) => {
                        warn!(epoch, %err, "failed connecting to herdr-core");
                        let _ = event_tx.send(SupervisorEvent::Disconnected {
                            epoch,
                            reason: format!("{err}"),
                        });
                    }
                }

                tokio::select! {
                    () = tokio::time::sleep(backoff) => {}
                    Some(cmd) = cmd_rx.recv() => {
                        if let SupervisorCommand::SwitchTarget(next) = cmd {
                            target = next;
                        }
                        backoff = Duration::from_millis(250);
                    }
                }
                backoff = (backoff * 2).min(Duration::from_secs(5));
            }
        });

        (supervisor, event_rx)
    }

    pub fn request_reconnect(&self) {
        let _ = self.cmd_tx.send(SupervisorCommand::Reconnect);
    }

    pub fn switch_target(&self, target: CoreTarget) {
        let _ = self.cmd_tx.send(SupervisorCommand::SwitchTarget(target));
    }
}
