//! Async Tokio client for `herdr-core` (`hc`) over framed Unix socket / Windows named pipe.

use crate::attach::{AttachEvent, AttachStream, OutboundCommand};
use crate::discovery::{CoreTarget, DiscoveryError, resolve_socket_path, start_core_server};
use crate::types::*;
use crate::wire::{self, Frame, FrameKind, SizeControl, read_frame, write_frame};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::sync::{Mutex, Notify, mpsc, oneshot, watch};
use tracing::{debug, warn};

const ATTACH_CHANNEL_CAP: usize = 256;
const EVENT_CHANNEL_CAP: usize = 512;

#[derive(Debug, thiserror::Error)]
pub enum ClientError {
    #[error("discovery error: {0}")]
    Discovery(#[from] DiscoveryError),
    #[error("wire error: {0}")]
    Wire(#[from] wire::WireError),
    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("rpc error: {0}")]
    Rpc(#[from] RpcError),
    #[error("connection closed")]
    Disconnected,
    #[error("handshake failed: {0}")]
    Handshake(String),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
}

impl ClientError {
    pub fn is_conflict(&self) -> bool {
        matches!(self, Self::Rpc(err) if err.kind() == Some("conflict"))
    }
    pub fn is_method_not_found(&self) -> bool {
        matches!(self, Self::Rpc(err) if err.code == -32601)
    }
}

trait AsyncReadWrite: AsyncRead + AsyncWrite + Send + Unpin {}
impl<T: AsyncRead + AsyncWrite + Send + Unpin> AsyncReadWrite for T {}

async fn open_stream(path: &Path) -> Result<Box<dyn AsyncReadWrite>, ClientError> {
    #[cfg(unix)]
    {
        let stream = tokio::net::UnixStream::connect(path).await?;
        Ok(Box::new(stream))
    }
    #[cfg(windows)]
    {
        use tokio::net::windows::named_pipe::ClientOptions;
        let client = ClientOptions::new().open(path)?;
        Ok(Box::new(client))
    }
}

async fn connect_raw(target: &CoreTarget) -> Result<Box<dyn AsyncReadWrite>, ClientError> {
    let socket_path = resolve_socket_path(target)?;
    match open_stream(&socket_path).await {
        Ok(stream) => Ok(stream),
        Err(first_err) if !target.connect_only => {
            debug!(
                ?socket_path,
                "core socket unavailable, attempting server start"
            );
            start_core_server(target).await?;
            let mut last_err = first_err;
            for _ in 0..30 {
                match open_stream(&socket_path).await {
                    Ok(stream) => return Ok(stream),
                    Err(err) => {
                        last_err = err;
                        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
                    }
                }
            }
            Err(last_err)
        }
        Err(err) => Err(err),
    }
}

/// Multiplexed connection to a running `herdr-core` daemon.
pub struct CoreClient {
    epoch: u64,
    hello: HelloResult,
    outbound: mpsc::UnboundedSender<OutboundCommand>,
    events_rx: Mutex<Option<mpsc::Receiver<SubscriptionMessage>>>,
    closed_tx: watch::Sender<bool>,
    _reader_task: tokio::task::JoinHandle<()>,
    _writer_task: tokio::task::JoinHandle<()>,
}

struct ChannelDispatch {
    tx: mpsc::Sender<AttachEvent>,
    size_tx: watch::Sender<SizeControl>,
    wake: Arc<Notify>,
}

enum PendingRequest {
    Standard(oneshot::Sender<Result<Value, RpcError>>),
    Attach {
        observe: bool,
        tx: oneshot::Sender<Result<(AttachResult, AttachStream), ClientError>>,
        outbound: mpsc::UnboundedSender<OutboundCommand>,
    },
    Subscribe {
        tx: oneshot::Sender<Result<SubscribeResult, ClientError>>,
    },
}

/// Monotonic connection epoch counter across reconnects.
#[derive(Debug, Default)]
pub struct ConnectionEpochs {
    next: AtomicU64,
}

impl ConnectionEpochs {
    pub fn next_epoch(&self) -> u64 {
        self.next.fetch_add(1, Ordering::SeqCst) + 1
    }
}

impl CoreClient {
    /// Connects to `target` (starting `hc server` unless `connect_only` is true),
    /// negotiates framed mode via `hello { framed: true }`, and spawns the multiplexer.
    pub async fn connect(target: &CoreTarget, epoch: u64) -> Result<Self, ClientError> {
        let stream = connect_raw(target).await?;
        Self::from_stream(stream, epoch).await
    }

    /// Connects over an arbitrary `AsyncRead + AsyncWrite` stream (great for tests).
    pub async fn from_stream<S>(stream: S, epoch: u64) -> Result<Self, ClientError>
    where
        S: AsyncRead + AsyncWrite + Send + Unpin + 'static,
    {
        let (read_half, mut write_half) = tokio::io::split(stream);
        let mut reader = BufReader::new(read_half);

        // Plain-mode handshake line before binary framing begins.
        let hello_req = json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "hello",
            "params": { "framed": true, "generation": 1 }
        });
        let line = format!("{hello_req}\n");
        write_half.write_all(line.as_bytes()).await?;
        write_half.flush().await?;

        let mut resp_line = String::new();
        let n = reader.read_line(&mut resp_line).await?;
        if n == 0 {
            return Err(ClientError::Handshake("EOF before hello response".into()));
        }
        let resp: Value = serde_json::from_str(resp_line.trim_end())?;
        if let Some(err_val) = resp.get("error").filter(|v| !v.is_null()) {
            let rpc_err: RpcError = serde_json::from_value(err_val.clone())?;
            return Err(ClientError::Rpc(rpc_err));
        }
        let hello: HelloResult = serde_json::from_value(resp["result"].clone())?;
        if !hello.framed {
            return Err(ClientError::Handshake(
                "core refused framed mode (`framed: false`)".into(),
            ));
        }

        let (outbound_tx, mut outbound_rx) = mpsc::unbounded_channel::<OutboundCommand>();
        let (events_tx, events_rx) = mpsc::channel::<SubscriptionMessage>(EVENT_CHANNEL_CAP);
        let pending: Arc<Mutex<HashMap<u64, PendingRequest>>> =
            Arc::new(Mutex::new(HashMap::new()));
        let channels: Arc<Mutex<HashMap<u32, ChannelDispatch>>> =
            Arc::new(Mutex::new(HashMap::new()));
        let sub_channels: Arc<Mutex<HashMap<u32, String>>> = Arc::new(Mutex::new(HashMap::new()));
        let (closed_tx, _closed_rx) = watch::channel(false);

        let pending_writer = Arc::clone(&pending);
        let channels_writer = Arc::clone(&channels);
        let sub_channels_writer = Arc::clone(&sub_channels);
        let closed_writer = closed_tx.clone();
        let outbound_for_attach = outbound_tx.clone();
        let outbound_for_reader = outbound_tx.clone();

        let writer_task = tokio::spawn(async move {
            let mut next_id: u64 = 2;
            while let Some(cmd) = outbound_rx.recv().await {
                match cmd {
                    OutboundCommand::Frame {
                        channel,
                        kind,
                        payload,
                    } => {
                        if let Err(err) =
                            write_frame(&mut write_half, channel, kind, &payload).await
                        {
                            warn!(?err, "failed writing frame");
                            break;
                        }
                    }
                    OutboundCommand::DropChannel(ch) => {
                        if let Some(removed) = channels_writer.lock().await.remove(&ch) {
                            removed.wake.notify_one();
                        }
                        sub_channels_writer.lock().await.remove(&ch);
                    }
                    OutboundCommand::Rpc { method, params, tx } => {
                        let id = next_id;
                        next_id += 1;
                        let req = json!({
                            "jsonrpc": "2.0",
                            "id": id,
                            "method": method,
                            "params": params,
                        });
                        let bytes = match serde_json::to_vec(&req) {
                            Ok(b) => b,
                            Err(err) => {
                                let _ = tx.send(Err(RpcError {
                                    code: -32602,
                                    message: err.to_string(),
                                    data: None,
                                }));
                                continue;
                            }
                        };
                        pending_writer
                            .lock()
                            .await
                            .insert(id, PendingRequest::Standard(tx));
                        if let Err(err) =
                            write_frame(&mut write_half, 0, FrameKind::Data, &bytes).await
                        {
                            warn!(?err, "failed writing rpc frame");
                            break;
                        }
                    }
                    OutboundCommand::AttachRpc { params, tx } => {
                        let id = next_id;
                        next_id += 1;
                        let observe = params
                            .get("observe")
                            .and_then(Value::as_bool)
                            .unwrap_or(false);
                        let req = json!({
                            "jsonrpc": "2.0",
                            "id": id,
                            "method": "terminal.attach",
                            "params": params,
                        });
                        let bytes = match serde_json::to_vec(&req) {
                            Ok(b) => b,
                            Err(err) => {
                                let _ = tx.send(Err(ClientError::Json(err)));
                                continue;
                            }
                        };
                        pending_writer.lock().await.insert(
                            id,
                            PendingRequest::Attach {
                                observe,
                                tx,
                                outbound: outbound_for_attach.clone(),
                            },
                        );
                        if let Err(err) =
                            write_frame(&mut write_half, 0, FrameKind::Data, &bytes).await
                        {
                            warn!(?err, "failed writing attach rpc frame");
                            break;
                        }
                    }
                    OutboundCommand::SubscribeRpc { params, tx } => {
                        let id = next_id;
                        next_id += 1;
                        let req = json!({
                            "jsonrpc": "2.0",
                            "id": id,
                            "method": "events.subscribe",
                            "params": params,
                        });
                        let bytes = match serde_json::to_vec(&req) {
                            Ok(b) => b,
                            Err(err) => {
                                let _ = tx.send(Err(ClientError::Json(err)));
                                continue;
                            }
                        };
                        pending_writer
                            .lock()
                            .await
                            .insert(id, PendingRequest::Subscribe { tx });
                        if let Err(err) =
                            write_frame(&mut write_half, 0, FrameKind::Data, &bytes).await
                        {
                            warn!(?err, "failed writing subscribe rpc frame");
                            break;
                        }
                    }
                }
            }
            let _ = closed_writer.send(true);
        });

        let pending_reader = Arc::clone(&pending);
        let channels_reader = Arc::clone(&channels);
        let sub_channels_reader = Arc::clone(&sub_channels);
        let closed_reader = closed_tx.clone();
        let reader_task = tokio::spawn(async move {
            loop {
                match read_frame(&mut reader).await {
                    Ok(Some(frame)) => {
                        handle_inbound_frame(
                            frame,
                            &pending_reader,
                            &channels_reader,
                            &sub_channels_reader,
                            &outbound_for_reader,
                            &events_tx,
                        )
                        .await;
                    }
                    Ok(None) => {
                        debug!("framed stream EOF");
                        break;
                    }
                    Err(err) => {
                        warn!(?err, "framed stream read error");
                        break;
                    }
                }
            }

            let _ = closed_reader.send(true);
            let mut pend = pending_reader.lock().await;
            for (_, req) in pend.drain() {
                match req {
                    PendingRequest::Standard(tx) => {
                        let _ = tx.send(Err(RpcError {
                            code: -32000,
                            message: "connection closed".into(),
                            data: None,
                        }));
                    }
                    PendingRequest::Attach { tx, .. } => {
                        let _ = tx.send(Err(ClientError::Disconnected));
                    }
                    PendingRequest::Subscribe { tx } => {
                        let _ = tx.send(Err(ClientError::Disconnected));
                    }
                }
            }
            sub_channels_reader.lock().await.clear();
            let mut chs = channels_reader.lock().await;
            for (_, ch) in chs.drain() {
                let _ = ch.tx.try_send(AttachEvent::Closed(None));
                ch.wake.notify_one();
            }
        });

        Ok(Self {
            epoch,
            hello,
            outbound: outbound_tx,
            events_rx: Mutex::new(Some(events_rx)),
            closed_tx,
            _reader_task: reader_task,
            _writer_task: writer_task,
        })
    }

    pub fn epoch(&self) -> u64 {
        self.epoch
    }

    pub fn hello_info(&self) -> &HelloResult {
        &self.hello
    }

    pub fn supports_method(&self, method: &str) -> bool {
        self.hello.methods.is_empty() || self.hello.methods.iter().any(|m| m == method)
    }

    pub fn supports_feature(&self, feature: &str) -> bool {
        self.hello.features.iter().any(|f| f == feature)
    }

    pub fn is_closed(&self) -> bool {
        *self.closed_tx.borrow()
    }

    pub fn closed_watch(&self) -> watch::Receiver<bool> {
        self.closed_tx.subscribe()
    }

    /// Takes ownership of the connection's `events.subscribe` notification stream.
    pub async fn take_events_receiver(&self) -> Option<mpsc::Receiver<SubscriptionMessage>> {
        self.events_rx.lock().await.take()
    }

    pub async fn call_raw(&self, method: &str, params: Value) -> Result<Value, ClientError> {
        let (tx, rx) = oneshot::channel();
        self.outbound
            .send(OutboundCommand::Rpc {
                method: method.to_string(),
                params,
                tx,
            })
            .map_err(|_| ClientError::Disconnected)?;
        let res = rx.await.map_err(|_| ClientError::Disconnected)?;
        res.map_err(ClientError::Rpc)
    }

    pub async fn call<P: Serialize, R: DeserializeOwned>(
        &self,
        method: &str,
        params: &P,
    ) -> Result<R, ClientError> {
        let val = serde_json::to_value(params)?;
        let res = self.call_raw(method, val).await?;
        Ok(serde_json::from_value(res)?)
    }

    pub async fn server_status(&self) -> Result<StatusResult, ClientError> {
        self.call("server.status", &json!({})).await
    }

    pub async fn server_stop(&self) -> Result<Value, ClientError> {
        self.call_raw("server.stop", json!({})).await
    }

    pub async fn server_restart(&self, environment: Option<Value>) -> Result<Value, ClientError> {
        let mut params = serde_json::Map::new();
        if let Some(env) = environment {
            params.insert("environment".into(), env);
        }
        self.call_raw("server.restart", Value::Object(params)).await
    }

    pub async fn templates_list(&self) -> Result<TemplatesResult, ClientError> {
        self.call("templates.list", &json!({})).await
    }

    pub async fn terminal_list(
        &self,
        all: bool,
        labels: Option<HashMap<String, String>>,
        on: Option<&str>,
    ) -> Result<ListResult, ClientError> {
        let mut params = serde_json::Map::new();
        params.insert("all".into(), json!(all));
        if let Some(labels) = labels {
            params.insert("labels".into(), json!(labels));
        }
        if let Some(on) = on {
            params.insert("on".into(), json!(on));
        }
        self.call("terminal.list", &Value::Object(params)).await
    }

    pub async fn terminal_get(&self, terminal: &str) -> Result<TerminalRecord, ClientError> {
        self.call("terminal.get", &json!({ "terminal": terminal }))
            .await
    }

    pub async fn terminal_run(&self, params: &RunParams) -> Result<TerminalRecord, ClientError> {
        self.call("terminal.run", params).await
    }

    pub async fn terminal_kill(&self, terminal: &str) -> Result<TerminalRecord, ClientError> {
        self.call("terminal.kill", &json!({ "terminal": terminal }))
            .await
    }

    pub async fn terminal_rm(&self, terminal: &str) -> Result<Value, ClientError> {
        self.call_raw("terminal.rm", json!({ "terminal": terminal }))
            .await
    }

    pub async fn terminal_keep(
        &self,
        terminal: &str,
        keep: bool,
    ) -> Result<TerminalRecord, ClientError> {
        self.call(
            "terminal.keep",
            &json!({ "terminal": terminal, "keep": keep }),
        )
        .await
    }

    pub async fn terminal_label(
        &self,
        terminal: &str,
        labels: HashMap<String, String>,
    ) -> Result<TerminalRecord, ClientError> {
        self.call(
            "terminal.label",
            &json!({ "terminal": terminal, "labels": labels }),
        )
        .await
    }

    pub async fn terminal_read(
        &self,
        terminal: &str,
        lines: Option<usize>,
    ) -> Result<ReadResult, ClientError> {
        let mut params = serde_json::Map::new();
        params.insert("terminal".into(), json!(terminal));
        if let Some(lines) = lines {
            params.insert("lines".into(), json!(lines));
        }
        self.call("terminal.read", &Value::Object(params)).await
    }

    pub async fn terminal_send(
        &self,
        terminal: &str,
        text: &str,
        wait: bool,
        force: bool,
    ) -> Result<SendResult, ClientError> {
        self.terminal_send_params(&SendParams {
            terminal: terminal.to_owned(),
            text: text.to_owned(),
            wait,
            force,
            ..Default::default()
        })
        .await
    }

    pub async fn terminal_send_params(
        &self,
        params: &SendParams,
    ) -> Result<SendResult, ClientError> {
        let mut body = serde_json::Map::new();
        body.insert("terminal".into(), json!(params.terminal));
        body.insert("text".into(), json!(params.text));
        body.insert("wait".into(), json!(params.wait));
        body.insert("force".into(), json!(params.force));
        if let Some(status) = &params.if_status {
            body.insert("if".into(), json!(status));
        }
        if let Some(timeout) = params.timeout {
            body.insert("timeout".into(), json!(timeout));
        }
        if let Some(caller) = &params.caller {
            body.insert("caller".into(), json!(caller));
        }
        self.call("terminal.send", &Value::Object(body)).await
    }

    pub async fn terminal_keys(
        &self,
        terminal: &str,
        keys: &[String],
    ) -> Result<Value, ClientError> {
        self.call_raw(
            "terminal.keys",
            json!({ "terminal": terminal, "keys": keys }),
        )
        .await
    }

    pub async fn terminal_keys_info(
        &self,
        terminal: &str,
        keys: &[String],
    ) -> Result<KeysResult, ClientError> {
        self.call(
            "terminal.keys",
            &json!({ "terminal": terminal, "keys": keys }),
        )
        .await
    }

    pub async fn terminal_interrupt(
        &self,
        terminal: &str,
        timeout_secs: Option<f64>,
    ) -> Result<Value, ClientError> {
        let mut params = serde_json::Map::new();
        params.insert("terminal".into(), json!(terminal));
        if let Some(t) = timeout_secs {
            params.insert("timeout".into(), json!(t));
        }
        self.call_raw("terminal.interrupt", Value::Object(params))
            .await
    }

    pub async fn terminal_interrupt_info(
        &self,
        terminal: &str,
        timeout_secs: Option<f64>,
    ) -> Result<InterruptResult, ClientError> {
        let mut params = serde_json::Map::new();
        params.insert("terminal".into(), json!(terminal));
        if let Some(t) = timeout_secs {
            params.insert("timeout".into(), json!(t));
        }
        self.call("terminal.interrupt", &Value::Object(params))
            .await
    }

    /// Writes a pasted file beside a live terminal. `terminal.put` types nothing:
    /// the caller pastes the returned path itself.
    pub async fn terminal_put(
        &self,
        terminal: &str,
        name: &str,
        data: &[u8],
    ) -> Result<PutResult, ClientError> {
        use base64::Engine as _;
        if data.is_empty() || data.len() > 8 * 1024 * 1024 {
            return Err(ClientError::Handshake(
                "terminal.put data must be between 1 byte and 8 MB".into(),
            ));
        }
        let encoded = base64::engine::general_purpose::STANDARD.encode(data);
        self.call(
            "terminal.put",
            &json!({ "terminal": terminal, "name": name, "data": encoded }),
        )
        .await
    }

    /// Attaches to a live terminal, registering its channel in the reader loop
    /// atomically before returning `AttachStream` so early frames are never dropped.
    pub async fn terminal_attach(
        &self,
        params: &AttachParams,
    ) -> Result<(AttachResult, AttachStream), ClientError> {
        let val = serde_json::to_value(params)?;
        let (tx, rx) = oneshot::channel();
        self.outbound
            .send(OutboundCommand::AttachRpc { params: val, tx })
            .map_err(|_| ClientError::Disconnected)?;
        rx.await.map_err(|_| ClientError::Disconnected)?
    }

    pub async fn events_subscribe(
        &self,
        terminal: Option<&str>,
        docs: &[String],
        labels: Option<HashMap<String, String>>,
    ) -> Result<SubscribeResult, ClientError> {
        self.events_subscribe_with(terminal, None, docs, labels)
            .await
    }

    pub async fn events_subscribe_with(
        &self,
        terminal: Option<&str>,
        children_of: Option<&str>,
        docs: &[String],
        labels: Option<HashMap<String, String>>,
    ) -> Result<SubscribeResult, ClientError> {
        let mut params = serde_json::Map::new();
        if let Some(t) = terminal {
            params.insert("terminal".into(), json!(t));
        }
        if let Some(parent) = children_of {
            params.insert("children_of".into(), json!(parent));
        }
        if !docs.is_empty() {
            params.insert("docs".into(), json!(docs));
        }
        if let Some(l) = labels {
            params.insert("labels".into(), json!(l));
        }
        let (tx, rx) = oneshot::channel();
        self.outbound
            .send(OutboundCommand::SubscribeRpc {
                params: Value::Object(params),
                tx,
            })
            .map_err(|_| ClientError::Disconnected)?;
        rx.await.map_err(|_| ClientError::Disconnected)?
    }

    pub async fn doc_get(&self, name: &str, on: Option<&str>) -> Result<DocGetResult, ClientError> {
        let mut params = serde_json::Map::new();
        params.insert("name".into(), json!(name));
        if let Some(on) = on {
            params.insert("on".into(), json!(on));
        }
        self.call("doc.get", &Value::Object(params)).await
    }

    pub async fn doc_set(
        &self,
        name: &str,
        value: Value,
        version: u64,
        on: Option<&str>,
    ) -> Result<DocSetResult, ClientError> {
        let mut params = serde_json::Map::new();
        params.insert("name".into(), json!(name));
        params.insert("value".into(), value);
        params.insert("version".into(), json!(version));
        if let Some(on) = on {
            params.insert("on".into(), json!(on));
        }
        self.call("doc.set", &Value::Object(params)).await
    }

    /// Reads `doc.get`, applies `mutate` to produce the next JSON value, and writes via
    /// `doc.set`, retrying up to `max_attempts` on `conflict`.
    pub async fn doc_update_with_retry<F>(
        &self,
        name: &str,
        on: Option<&str>,
        max_attempts: usize,
        mut mutate: F,
    ) -> Result<DocSetResult, ClientError>
    where
        F: FnMut(Option<&Value>) -> Value,
    {
        let attempts = max_attempts.max(1);
        for attempt in 0..attempts {
            let current = self.doc_get(name, on).await?;
            let existing = if current.version == 0 && current.value.is_null() {
                None
            } else {
                Some(&current.value)
            };
            let next_val = mutate(existing);
            match self.doc_set(name, next_val, current.version, on).await {
                Ok(res) => return Ok(res),
                Err(err) if err.is_conflict() && attempt + 1 < attempts => continue,
                Err(err) => return Err(err),
            }
        }
        unreachable!()
    }

    pub async fn machine_list(&self) -> Result<MachineListResult, ClientError> {
        self.call("machine.list", &json!({})).await
    }

    pub async fn machine_add(
        &self,
        target: Option<&str>,
        name: Option<&str>,
        session: Option<&str>,
        via: Option<&str>,
        temporary: bool,
    ) -> Result<Machine, ClientError> {
        let mut params = serde_json::Map::new();
        if let Some(target) = target.filter(|t| !t.trim().is_empty()) {
            params.insert("target".into(), json!(target));
        }
        if let Some(name) = name.filter(|n| !n.trim().is_empty()) {
            params.insert("name".into(), json!(name));
        }
        if let Some(session) = session.filter(|s| !s.trim().is_empty()) {
            params.insert("session".into(), json!(session));
        }
        if let Some(via) = via.filter(|v| !v.trim().is_empty()) {
            params.insert("via".into(), json!(via));
        }
        if temporary {
            params.insert("temporary".into(), json!(true));
        }
        self.call("machine.add", &Value::Object(params)).await
    }

    pub async fn machine_connect(&self, machine: &str) -> Result<MachineView, ClientError> {
        self.call("machine.connect", &json!({ "machine": machine }))
            .await
    }

    pub async fn machine_rename(
        &self,
        machine: &str,
        new_name: &str,
    ) -> Result<Machine, ClientError> {
        self.call(
            "machine.rename",
            &json!({ "machine": machine, "new_name": new_name }),
        )
        .await
    }

    pub async fn machine_rm(&self, machine: &str, ssh_only: bool) -> Result<Value, ClientError> {
        self.call_raw(
            "machine.rm",
            json!({ "machine": machine, "ssh_only": ssh_only }),
        )
        .await
    }

    pub async fn machine_exec(
        &self,
        on: Option<&str>,
        argv: &[String],
        line: Option<&str>,
        cwd: Option<&str>,
        timeout_secs: Option<f64>,
    ) -> Result<ExecResult, ClientError> {
        self.machine_exec_params(&ExecParams {
            on: on.map(str::to_owned),
            argv: argv.to_vec(),
            line: line.map(str::to_owned),
            cwd: cwd.map(str::to_owned),
            env: BTreeMap::new(),
            input: None,
            timeout: timeout_secs,
        })
        .await
    }

    pub async fn machine_exec_params(
        &self,
        params: &ExecParams,
    ) -> Result<ExecResult, ClientError> {
        use base64::Engine as _;
        let mut body = serde_json::Map::new();
        if let Some(on) = &params.on {
            body.insert("on".into(), json!(on));
        }
        if !params.argv.is_empty() {
            body.insert("argv".into(), json!(params.argv));
        }
        if let Some(line) = &params.line {
            body.insert("line".into(), json!(line));
        }
        if let Some(cwd) = &params.cwd {
            body.insert("cwd".into(), json!(cwd));
        }
        if !params.env.is_empty() {
            body.insert("env".into(), json!(params.env));
        }
        if let Some(input) = &params.input {
            if input.len() > 8 * 1024 * 1024 {
                return Err(ClientError::Handshake(
                    "machine.exec input must be at most 8 MB".into(),
                ));
            }
            let encoded = base64::engine::general_purpose::STANDARD.encode(input);
            body.insert("input".into(), json!(encoded));
        }
        if let Some(t) = params.timeout {
            body.insert("timeout".into(), json!(t));
        }
        self.call("machine.exec", &Value::Object(body)).await
    }

    pub async fn network_status(&self) -> Result<NetworkStatusResult, ClientError> {
        self.call("network.status", &json!({})).await
    }

    pub async fn network_invite_list(&self) -> Result<NetworkInviteListResult, ClientError> {
        self.call("network.invite.list", &json!({})).await
    }

    pub async fn network_invite_create(
        &self,
        admin: bool,
        ttl: Option<&str>,
    ) -> Result<NetworkInviteResult, ClientError> {
        self.network_invite_create_with(&NetworkInviteCreateOptions {
            admin,
            ttl: ttl.map(str::to_owned),
            ..Default::default()
        })
        .await
    }

    pub async fn network_invite_create_with(
        &self,
        opts: &NetworkInviteCreateOptions,
    ) -> Result<NetworkInviteResult, ClientError> {
        let mut params = serde_json::Map::new();
        params.insert("admin".into(), json!(opts.admin));
        if opts.hidden {
            params.insert("hidden".into(), json!(true));
        }
        if let Some(inbound) = opts.inbound.as_deref().filter(|s| !s.trim().is_empty()) {
            params.insert("inbound".into(), json!(inbound));
        }
        if let Some(outbound) = opts.outbound.as_deref().filter(|s| !s.trim().is_empty()) {
            params.insert("outbound".into(), json!(outbound));
        }
        if let Some(ttl) = opts.ttl.as_deref().filter(|s| !s.trim().is_empty()) {
            params.insert("ttl".into(), json!(ttl));
        }
        self.call("network.invite.create", &Value::Object(params))
            .await
    }

    pub async fn network_invite_cancel(&self, id: &str) -> Result<Value, ClientError> {
        self.call_raw("network.invite.cancel", json!({ "id": id }))
            .await
    }

    pub async fn network_leave(&self) -> Result<Value, ClientError> {
        self.call_raw("network.leave", json!({})).await
    }

    /// Starts a hosted login and returns the browser approval URL and code.
    pub async fn network_login_start(
        &self,
        cloud_url: Option<&str>,
        name: Option<&str>,
    ) -> Result<NetworkLoginStartResult, ClientError> {
        let mut params = serde_json::Map::new();
        if let Some(url) = cloud_url {
            params.insert("cloud_url".into(), json!(url));
        }
        if let Some(name) = name {
            params.insert("name".into(), json!(name));
        }
        self.call("network.login.start", &Value::Object(params))
            .await
    }

    /// Waits for hosted login approval and enrolls this device.
    pub async fn network_login_wait(&self) -> Result<NetworkLoginWaitResult, ClientError> {
        self.call("network.login.wait", &json!({})).await
    }

    /// Cancels this core's pending hosted login.
    pub async fn network_login_cancel(&self) -> Result<NetworkLoginCancelResult, ClientError> {
        self.call("network.login.cancel", &json!({})).await
    }

    /// Replaces the self-hosted relay endpoints for this network.
    pub async fn network_relays(
        &self,
        claim_token: Option<&str>,
        relays: &[RelayEndpointView],
    ) -> Result<NetworkRelaysResult, ClientError> {
        let mut params = serde_json::Map::new();
        if let Some(token) = claim_token {
            params.insert("claim_token".into(), json!(token));
        }
        params.insert("relays".into(), json!(relays));
        self.call("network.relays", &Value::Object(params)).await
    }

    /// Updates a network device's inbound/outbound scope, admin role, or expiry.
    pub async fn machine_access(
        &self,
        machine: &str,
        options: MachineAccessOptions,
    ) -> Result<NetworkAccessResult, ClientError> {
        let mut params = serde_json::Map::new();
        params.insert("machine".into(), json!(machine));
        if let Some(admin) = options.admin {
            params.insert("admin".into(), json!(admin));
        }
        if let Some(extend) = options.extend {
            params.insert("extend".into(), json!(extend));
        }
        if let Some(inbound) = options.inbound {
            params.insert("inbound".into(), json!(inbound));
        }
        if let Some(outbound) = options.outbound {
            params.insert("outbound".into(), json!(outbound));
        }
        if options.no_expiry {
            params.insert("no_expiry".into(), json!(true));
        }
        self.call("machine.access", &Value::Object(params)).await
    }

    /// Blocks or unblocks a network device locally on this core.
    pub async fn machine_block(
        &self,
        machine: &str,
        off: bool,
    ) -> Result<NetworkBlockResult, ClientError> {
        let mut params = serde_json::Map::new();
        params.insert("machine".into(), json!(machine));
        if off {
            params.insert("off".into(), json!(true));
        }
        self.call("machine.block", &Value::Object(params)).await
    }

    /// Reads lines of a text file here or on another machine.
    pub async fn file_read(
        &self,
        path: &str,
        on: Option<&str>,
        cwd: Option<&str>,
        offset: Option<u64>,
        limit: Option<u64>,
    ) -> Result<FileReadResult, ClientError> {
        let mut params = serde_json::Map::new();
        params.insert("path".into(), json!(path));
        if let Some(on) = on {
            params.insert("on".into(), json!(on));
        }
        if let Some(cwd) = cwd {
            params.insert("cwd".into(), json!(cwd));
        }
        if let Some(offset) = offset {
            params.insert("offset".into(), json!(offset));
        }
        if let Some(limit) = limit {
            params.insert("limit".into(), json!(limit));
        }
        self.call("file.read", &Value::Object(params)).await
    }

    /// Atomically writes a file here or on another machine.
    pub async fn file_write(
        &self,
        path: &str,
        data: &[u8],
        on: Option<&str>,
        cwd: Option<&str>,
    ) -> Result<FileResult, ClientError> {
        use base64::Engine as _;
        if data.len() > 8 * 1024 * 1024 {
            return Err(ClientError::Handshake(
                "file.write data must be at most 8 MB".into(),
            ));
        }
        let encoded = base64::engine::general_purpose::STANDARD.encode(data);
        let mut params = serde_json::Map::new();
        params.insert("path".into(), json!(path));
        params.insert("data".into(), json!(encoded));
        if let Some(on) = on {
            params.insert("on".into(), json!(on));
        }
        if let Some(cwd) = cwd {
            params.insert("cwd".into(), json!(cwd));
        }
        self.call("file.write", &Value::Object(params)).await
    }

    /// Applies all-or-nothing exact-text edits to a file here or on another machine.
    pub async fn file_edit(
        &self,
        path: &str,
        edits: &[Edit],
        on: Option<&str>,
        cwd: Option<&str>,
    ) -> Result<FileResult, ClientError> {
        let mut params = serde_json::Map::new();
        params.insert("path".into(), json!(path));
        params.insert("edits".into(), json!(edits));
        if let Some(on) = on {
            params.insert("on".into(), json!(on));
        }
        if let Some(cwd) = cwd {
            params.insert("cwd".into(), json!(cwd));
        }
        self.call("file.edit", &Value::Object(params)).await
    }

    /// Returns the server's OpenRPC document.
    pub async fn rpc_discover(&self) -> Result<Value, ClientError> {
        self.call_raw("rpc.discover", json!({})).await
    }
}

/// Runs `terminal.wait` over a dedicated short-lived framed connection so dropping
/// the returned future closes that socket immediately (cancelling the server wait).
pub async fn wait_terminal_cancellable(
    target: &CoreTarget,
    terminal: Option<&str>,
    output: Option<&str>,
    children: Option<&str>,
    timeout_secs: Option<f64>,
) -> Result<WaitResult, ClientError> {
    let client = CoreClient::connect(target, 0).await?;
    let mut params = serde_json::Map::new();
    if let Some(t) = terminal {
        params.insert("terminal".into(), json!(t));
    }
    if let Some(o) = output {
        params.insert("output".into(), json!(o));
    }
    if let Some(c) = children {
        params.insert("children".into(), json!(c));
    }
    if let Some(timeout) = timeout_secs {
        params.insert("timeout".into(), json!(timeout));
    }
    client.call("terminal.wait", &Value::Object(params)).await
}

fn parse_rpc_error(err_val: &Value) -> RpcError {
    serde_json::from_value(err_val.clone()).unwrap_or(RpcError {
        code: -32603,
        message: err_val.to_string(),
        data: None,
    })
}

fn parse_subscription_notification(msg: &Value) -> Option<SubscriptionMessage> {
    let method = msg.get("method").and_then(Value::as_str)?;
    let params = msg.get("params").cloned().unwrap_or(Value::Null);
    match method {
        "event" => serde_json::from_value::<CoreEvent>(params)
            .ok()
            .map(SubscriptionMessage::Event),
        "heartbeat" => Some(SubscriptionMessage::Heartbeat),
        "missed" => {
            let seq = params.get("seq").and_then(Value::as_u64).unwrap_or(0);
            let terminals = params
                .get("terminals")
                .cloned()
                .and_then(|v| serde_json::from_value::<Vec<TerminalRecord>>(v).ok())
                .unwrap_or_default();
            Some(SubscriptionMessage::Missed { seq, terminals })
        }
        _ => None,
    }
}

async fn emit_subscription_message(
    events_tx: &mpsc::Sender<SubscriptionMessage>,
    item: SubscriptionMessage,
) {
    if let Err(err) = events_tx.try_send(item) {
        warn!(
            ?err,
            "dropping subscription event because channel is full/closed"
        );
    }
}

async fn handle_inbound_frame(
    frame: Frame,
    pending: &Arc<Mutex<HashMap<u64, PendingRequest>>>,
    channels: &Arc<Mutex<HashMap<u32, ChannelDispatch>>>,
    sub_channels: &Arc<Mutex<HashMap<u32, String>>>,
    outbound: &mpsc::UnboundedSender<OutboundCommand>,
    events_tx: &mpsc::Sender<SubscriptionMessage>,
) {
    if frame.channel == 0 {
        if frame.kind != FrameKind::Data {
            return;
        }
        let Ok(msg) = serde_json::from_slice::<Value>(&frame.payload) else {
            return;
        };
        if let Some(id) = msg.get("id").and_then(Value::as_u64) {
            if let Some(req) = pending.lock().await.remove(&id) {
                match req {
                    PendingRequest::Standard(tx) => {
                        if let Some(err_val) = msg.get("error").filter(|v| !v.is_null()) {
                            let _ = tx.send(Err(parse_rpc_error(err_val)));
                        } else {
                            let _ = tx.send(Ok(msg.get("result").cloned().unwrap_or(Value::Null)));
                        }
                    }
                    PendingRequest::Attach {
                        observe,
                        tx,
                        outbound,
                    } => {
                        if let Some(err_val) = msg.get("error").filter(|v| !v.is_null()) {
                            let _ = tx.send(Err(ClientError::Rpc(parse_rpc_error(err_val))));
                            return;
                        }
                        let res_val = msg.get("result").cloned().unwrap_or(Value::Null);
                        match serde_json::from_value::<AttachResult>(res_val) {
                            Ok(res) => {
                                let (ch_tx, ch_rx) = mpsc::channel(ATTACH_CHANNEL_CAP);
                                let leads = !observe;
                                let (size_tx, size_rx) = watch::channel(SizeControl {
                                    cols: res.terminal.cols,
                                    rows: res.terminal.rows,
                                    leads,
                                });
                                let wake = Arc::new(Notify::new());
                                channels.lock().await.insert(
                                    res.channel,
                                    ChannelDispatch {
                                        tx: ch_tx,
                                        size_tx,
                                        wake: Arc::clone(&wake),
                                    },
                                );
                                let stream = AttachStream::new(
                                    res.channel,
                                    res.terminal.address.clone(),
                                    outbound,
                                    ch_rx,
                                    size_rx,
                                    wake,
                                    res.size_control,
                                );
                                let _ = tx.send(Ok((res, stream)));
                            }
                            Err(err) => {
                                let _ = tx.send(Err(ClientError::Json(err)));
                            }
                        }
                    }
                    PendingRequest::Subscribe { tx } => {
                        if let Some(err_val) = msg.get("error").filter(|v| !v.is_null()) {
                            let _ = tx.send(Err(ClientError::Rpc(parse_rpc_error(err_val))));
                            return;
                        }
                        let res_val = msg.get("result").cloned().unwrap_or(Value::Null);
                        match serde_json::from_value::<SubscribeResult>(res_val) {
                            Ok(res) => {
                                if let Some(ch) = res.channel.filter(|&c| c > 0) {
                                    sub_channels.lock().await.insert(ch, String::new());
                                }
                                let _ = tx.send(Ok(res));
                            }
                            Err(err) => {
                                let _ = tx.send(Err(ClientError::Json(err)));
                            }
                        }
                    }
                }
            }
            return;
        }

        if let Some(item) = parse_subscription_notification(&msg) {
            emit_subscription_message(events_tx, item).await;
        }
        return;
    }

    let is_sub_channel = sub_channels.lock().await.contains_key(&frame.channel);
    if is_sub_channel {
        match frame.kind {
            FrameKind::Data => {
                if !frame.payload.is_empty() {
                    let credit = u32::try_from(frame.payload.len()).unwrap_or(u32::MAX);
                    let _ = outbound.send(OutboundCommand::Frame {
                        channel: frame.channel,
                        kind: FrameKind::Credit,
                        payload: wire::encode_credit(credit).to_vec(),
                    });
                }
                let lines: Vec<String> = {
                    let mut subs = sub_channels.lock().await;
                    let Some(buf) = subs.get_mut(&frame.channel) else {
                        return;
                    };
                    buf.push_str(&String::from_utf8_lossy(&frame.payload));
                    let mut ready = Vec::new();
                    while let Some(pos) = buf.find('\n') {
                        let line = buf[..pos].trim().to_owned();
                        buf.drain(..=pos);
                        if !line.is_empty() {
                            ready.push(line);
                        }
                    }
                    if ready.is_empty()
                        && !buf.trim().is_empty()
                        && serde_json::from_str::<Value>(buf.trim()).is_ok()
                    {
                        ready.push(std::mem::take(buf).trim().to_owned());
                    }
                    ready
                };
                for line in lines {
                    if let Ok(msg) = serde_json::from_str::<Value>(&line)
                        && let Some(item) = parse_subscription_notification(&msg)
                    {
                        emit_subscription_message(events_tx, item).await;
                    }
                }
            }
            FrameKind::Close => {
                sub_channels.lock().await.remove(&frame.channel);
            }
            _ => {}
        }
        return;
    }

    let mut chs = channels.lock().await;
    let Some(dispatch) = chs.get(&frame.channel) else {
        return;
    };
    match frame.kind {
        FrameKind::Data => {
            let _ = dispatch.tx.send(AttachEvent::Data(frame.payload)).await;
            dispatch.wake.notify_one();
        }
        FrameKind::SizeControl => {
            if let Ok(sc) = wire::decode_size_control(&frame.payload) {
                let _ = dispatch.size_tx.send(sc);
                let _ = dispatch.tx.send(AttachEvent::SizeControl(sc)).await;
                dispatch.wake.notify_one();
            }
        }
        FrameKind::Resize => {
            if let Ok((cols, rows)) = wire::decode_resize(&frame.payload) {
                let leads = dispatch.size_tx.borrow().leads;
                let sc = SizeControl { cols, rows, leads };
                let _ = dispatch.size_tx.send(sc);
                let _ = dispatch.tx.send(AttachEvent::SizeControl(sc)).await;
                dispatch.wake.notify_one();
            }
        }
        FrameKind::Close => {
            let reason = if frame.payload.is_empty() {
                None
            } else {
                serde_json::from_slice::<Value>(&frame.payload).ok()
            };
            let _ = dispatch.tx.send(AttachEvent::Closed(reason)).await;
            dispatch.wake.notify_one();
            chs.remove(&frame.channel);
        }
        _ => {}
    }
}
