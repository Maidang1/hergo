//! Attach stream handle for a live `herdr-core` terminal on a framed channel.

use crate::types::{Display, RpcError};
use crate::wire::{self, CREDIT_THRESHOLD, FrameKind, SizeControl, encode_credit, encode_resize};
use serde_json::Value;
use std::sync::Arc;
use tokio::sync::{Notify, mpsc, watch};

#[derive(Debug)]
pub(crate) enum OutboundCommand {
    Frame {
        channel: u32,
        kind: FrameKind,
        payload: Vec<u8>,
    },
    Rpc {
        method: String,
        params: Value,
        tx: tokio::sync::oneshot::Sender<Result<Value, RpcError>>,
    },
    AttachRpc {
        params: Value,
        tx: tokio::sync::oneshot::Sender<
            Result<(crate::types::AttachResult, AttachStream), crate::client::ClientError>,
        >,
    },
    SubscribeRpc {
        params: Value,
        tx: tokio::sync::oneshot::Sender<
            Result<crate::types::SubscribeResult, crate::client::ClientError>,
        >,
    },
    DropChannel(u32),
}

#[derive(Debug, Clone, PartialEq)]
pub enum AttachEvent {
    Data(Vec<u8>),
    SizeControl(SizeControl),
    Closed(Option<Value>),
}

/// Handle to an attached terminal stream on channel `channel > 0`.
#[derive(Debug)]
pub struct AttachStream {
    channel: u32,
    terminal: String,
    outbound: mpsc::UnboundedSender<OutboundCommand>,
    inbound: mpsc::Receiver<AttachEvent>,
    size_control_rx: watch::Receiver<SizeControl>,
    wake: Arc<Notify>,
    server_size_control: bool,
    pending_credit: usize,
    closed: bool,
}

impl AttachStream {
    pub(crate) fn new(
        channel: u32,
        terminal: String,
        outbound: mpsc::UnboundedSender<OutboundCommand>,
        inbound: mpsc::Receiver<AttachEvent>,
        size_control_rx: watch::Receiver<SizeControl>,
        wake: Arc<Notify>,
        server_size_control: bool,
    ) -> Self {
        Self {
            channel,
            terminal,
            outbound,
            inbound,
            size_control_rx,
            wake,
            server_size_control,
            pending_credit: 0,
            closed: false,
        }
    }

    pub fn channel(&self) -> u32 {
        self.channel
    }

    pub fn terminal(&self) -> &str {
        &self.terminal
    }

    pub fn size_control(&self) -> SizeControl {
        *self.size_control_rx.borrow()
    }

    pub fn server_size_control(&self) -> bool {
        self.server_size_control
    }

    /// Wakes UI consumers when the reader task queues data, a size update, or closure.
    pub fn notifier(&self) -> Arc<Notify> {
        Arc::clone(&self.wake)
    }

    /// Receives the next attach event and replenishes flow-control `CREDIT`
    /// automatically when buffered bytes exceed [`CREDIT_THRESHOLD`].
    pub async fn recv(&mut self) -> Option<AttachEvent> {
        let ev = self.inbound.recv().await?;
        match &ev {
            AttachEvent::Data(bytes) => {
                self.pending_credit += bytes.len();
                if self.pending_credit >= CREDIT_THRESHOLD {
                    self.flush_credit();
                }
            }
            AttachEvent::Closed(_) => {
                self.closed = true;
            }
            AttachEvent::SizeControl(_) => {}
        }
        Some(ev)
    }

    pub fn try_recv(&mut self) -> Result<AttachEvent, mpsc::error::TryRecvError> {
        let ev = self.inbound.try_recv()?;
        match &ev {
            AttachEvent::Data(bytes) => {
                self.pending_credit += bytes.len();
                if self.pending_credit >= CREDIT_THRESHOLD {
                    self.flush_credit();
                }
            }
            AttachEvent::Closed(_) => {
                self.closed = true;
            }
            AttachEvent::SizeControl(_) => {}
        }
        Ok(ev)
    }

    /// Flushes any accumulated `CREDIT` immediately (useful after draining a batch).
    pub fn flush_credit(&mut self) {
        if self.pending_credit == 0 || self.closed {
            return;
        }
        let chunk = self.pending_credit.min(wire::WINDOW) as u32;
        self.pending_credit -= chunk as usize;
        let _ = self.outbound.send(OutboundCommand::Frame {
            channel: self.channel,
            kind: FrameKind::Credit,
            payload: encode_credit(chunk).to_vec(),
        });
    }

    pub fn write_input(&self, bytes: &[u8]) -> bool {
        if self.closed || bytes.is_empty() {
            return false;
        }
        self.outbound
            .send(OutboundCommand::Frame {
                channel: self.channel,
                kind: FrameKind::Data,
                payload: bytes.to_vec(),
            })
            .is_ok()
    }

    pub fn write_automatic(&self, bytes: &[u8]) -> bool {
        if self.closed || bytes.is_empty() {
            return false;
        }
        self.outbound
            .send(OutboundCommand::Frame {
                channel: self.channel,
                kind: FrameKind::AutomaticInput,
                payload: bytes.to_vec(),
            })
            .is_ok()
    }

    pub fn resize(&self, cols: u16, rows: u16) -> bool {
        if self.closed || cols == 0 || rows == 0 {
            return false;
        }
        self.outbound
            .send(OutboundCommand::Frame {
                channel: self.channel,
                kind: FrameKind::Resize,
                payload: encode_resize(cols, rows).to_vec(),
            })
            .is_ok()
    }

    pub fn set_focus(&self, focused: bool) -> bool {
        if self.closed {
            return false;
        }
        self.outbound
            .send(OutboundCommand::Frame {
                channel: self.channel,
                kind: FrameKind::Focus,
                payload: vec![u8::from(focused)],
            })
            .is_ok()
    }

    pub fn set_display(&self, display: &Display) -> bool {
        if self.closed {
            return false;
        }
        let Ok(payload) = serde_json::to_vec(display) else {
            return false;
        };
        self.outbound
            .send(OutboundCommand::Frame {
                channel: self.channel,
                kind: FrameKind::Facts,
                payload,
            })
            .is_ok()
    }

    pub fn detach(mut self) {
        self.send_close();
    }

    fn send_close(&mut self) {
        if self.closed {
            return;
        }
        self.closed = true;
        let _ = self.outbound.send(OutboundCommand::Frame {
            channel: self.channel,
            kind: FrameKind::Close,
            payload: Vec::new(),
        });
        let _ = self
            .outbound
            .send(OutboundCommand::DropChannel(self.channel));
    }
}

impl Drop for AttachStream {
    fn drop(&mut self) {
        self.send_close();
    }
}
