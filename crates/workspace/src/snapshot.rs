//! The terminals and machines a core has, as one consistent set of facts.
//!
//! The core is the only authority on what exists. Everything this crate shows
//! is a projection of a [`TerminalSnapshot`], and the projection never talks to
//! the core itself.
//!
//! A snapshot starts from one of two results. `events.subscribe` returns a
//! snapshot plus the sequence number later events continue from;
//! `terminal.list` returns terminals and machines without a sequence. After
//! that, [`TerminalSnapshot::apply`] folds each change in. Every terminal has
//! one address and appears once.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Instant;

use serde_json::{Map, Value};
use thiserror::Error;

use crate::identity::{Epoch, SessionState, SnapshotRevision, Stale, Stamp, TargetId};
use crate::machine::{CoreInfo, MachineError, MachineInfo, parse_embedded_machines};
use crate::terminal::{TERMINAL_FIELDS, Terminal};

/// Why a result from the core could not be read as a snapshot.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum SnapshotError {
    #[error("the result is not a JSON object")]
    NotAnObject,
    #[error("the result has no `terminals` array")]
    MissingTerminals,
    #[error("terminal entry {0} is malformed: {1}")]
    MalformedTerminal(usize, String),
    #[error("terminal entry {0} has an empty address")]
    MissingAddress(usize),
    #[error("terminal {1:?} is listed twice")]
    DuplicateAddress(usize, String),
    #[error(transparent)]
    Machine(#[from] MachineError),
}

/// The terminals of one core, with the machines it has added.
///
/// Terminals keep the order the core listed them in. A snapshot is replaced
/// wholesale; it is cheap to clone and may be shared between readers.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TerminalSnapshot {
    seq: u64,
    terminals: Vec<Terminal>,
    index: BTreeMap<String, usize>,
    machines: Vec<MachineInfo>,
    core: Option<CoreInfo>,
    hidden_finished: u64,
}

/// What folding an event into a snapshot did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApplyOutcome {
    /// The facts changed.
    Changed,
    /// The event carried nothing that changes the facts.
    Unchanged,
    /// The event is older than the snapshot, or repeats one already folded in.
    Stale,
    /// The subscriber fell behind. The core follows a `missed` notice with a
    /// fresh snapshot; the caller waits for that and installs it whole.
    Missed,
}

/// The kind of change an event reports. The first eleven are the fact changes
/// `events.subscribe` documents.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum EventKind {
    Created,
    Lost,
    Restarted,
    Keep,
    Finished,
    Removed,
    Status,
    Turn,
    Title,
    Labels,
    Size,
    /// A document changed. Documents are read back with `doc.get`.
    Doc,
    /// Sent every 15 seconds while nothing changes.
    Heartbeat,
    /// The subscriber fell behind; a fresh snapshot follows.
    Missed,
    /// A kind this build does not know.
    Other(String),
}

impl EventKind {
    #[must_use]
    pub fn parse(word: &str) -> Self {
        match word {
            "created" => Self::Created,
            "lost" => Self::Lost,
            "restarted" => Self::Restarted,
            "keep" => Self::Keep,
            "finished" => Self::Finished,
            "removed" => Self::Removed,
            "status" => Self::Status,
            "turn" => Self::Turn,
            "title" => Self::Title,
            "labels" => Self::Labels,
            "size" => Self::Size,
            "doc" => Self::Doc,
            "heartbeat" => Self::Heartbeat,
            "missed" => Self::Missed,
            other => Self::Other(other.to_owned()),
        }
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        match self {
            Self::Created => "created",
            Self::Lost => "lost",
            Self::Restarted => "restarted",
            Self::Keep => "keep",
            Self::Finished => "finished",
            Self::Removed => "removed",
            Self::Status => "status",
            Self::Turn => "turn",
            Self::Title => "title",
            Self::Labels => "labels",
            Self::Size => "size",
            Self::Doc => "doc",
            Self::Heartbeat => "heartbeat",
            Self::Missed => "missed",
            Self::Other(word) => word,
        }
    }
}

/// One change to a terminal, parsed from a notification.
///
/// The OpenRPC document lists the kinds of change but not the shape of the
/// notification, so [`Event::parse`] accepts either of the two shapes the
/// core's own client suggests: the change as its own JSON object, or wrapped
/// as the `params` of a JSON-RPC notification whose `method` is the kind. An
/// event may carry the terminal's complete facts or only the fields that
/// changed.
#[derive(Debug, Clone, PartialEq)]
pub struct Event {
    /// The event's sequence number, when it has one.
    pub seq: Option<u64>,
    pub kind: EventKind,
    /// The terminal the change concerns, qualified with its machine.
    pub address: String,
    /// The document name for `EventKind::Doc` notifications, when known.
    pub doc_name: Option<String>,
    /// The complete facts, when the core sent them.
    pub terminal: Option<Terminal>,
    /// The fields that changed, when the core sent only those.
    pub patch: Map<String, Value>,
}

/// Why a notification could not be read as an event.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum EventError {
    #[error("the notification is not a JSON object")]
    NotAnObject,
    #[error("the notification does not say what kind of change it is")]
    MissingKind,
    #[error("a {0} change does not name a terminal")]
    MissingAddress(String),
    #[error("the terminal facts in the notification are malformed: {0}")]
    MalformedTerminal(String),
}

/// Keys that describe the event rather than the terminal.
const EVENT_KEYS: &[&str] = &[
    "jsonrpc", "method", "params", "id", "seq", "machine", "event", "kind", "type",
];

impl Event {
    /// Reads one notification. `value` is the `params` object of a JSON-RPC
    /// notification, the whole notification, or a line of `hc events --json`.
    pub fn parse(value: &Value) -> Result<Self, EventError> {
        let object = value.as_object().ok_or(EventError::NotAnObject)?;
        // A JSON-RPC notification carries the change in `params`.
        if let Some(params) = object
            .get("params")
            .filter(|_| object.contains_key("method"))
        {
            let method = object.get("method").and_then(Value::as_str).unwrap_or("");
            let params = params.as_object().ok_or(EventError::NotAnObject)?;
            return Self::from_parts(Some(method), params);
        }
        Self::from_parts(None, object)
    }

    fn from_parts(method: Option<&str>, object: &Map<String, Value>) -> Result<Self, EventError> {
        let word = ["event", "kind", "type"]
            .iter()
            .find_map(|key| object.get(*key).and_then(Value::as_str))
            .or(method)
            .ok_or(EventError::MissingKind)?;
        let kind = EventKind::parse(word);
        let seq = object.get("seq").and_then(Value::as_u64);

        let mut address = String::new();
        let mut doc_name = object
            .get("name")
            .and_then(Value::as_str)
            .map(str::to_owned);
        let mut terminal = None;
        let mut patch = Map::new();
        for (key, value) in object {
            if EVENT_KEYS.contains(&key.as_str()) {
                continue;
            }
            match key.as_str() {
                "terminal" => match value {
                    Value::String(name) => address = name.clone(),
                    Value::Object(_) => {
                        let parsed: Terminal = serde_json::from_value(value.clone())
                            .map_err(|error| EventError::MalformedTerminal(error.to_string()))?;
                        address = parsed.address.clone();
                        terminal = Some(parsed);
                    }
                    _ => {}
                },
                "address" | "terminal_address" => {
                    if let Some(name) = value.as_str() {
                        address = name.to_owned();
                    }
                }
                "data" => match value {
                    Value::Object(data_obj) => {
                        if kind == EventKind::Doc {
                            if let Some(name) = data_obj.get("name").and_then(Value::as_str) {
                                doc_name = Some(name.to_owned());
                            }
                        } else if (matches!(kind, EventKind::Created | EventKind::Restarted)
                            || (data_obj.contains_key("address") && data_obj.contains_key("state")))
                            && let Ok(parsed) =
                                serde_json::from_value::<Terminal>(Value::Object(data_obj.clone()))
                        {
                            if address.is_empty() {
                                address = parsed.address.clone();
                            }
                            terminal = Some(parsed);
                        } else {
                            for (k, v) in data_obj {
                                if (k == "terminal" || k == "address")
                                    && address.is_empty()
                                    && let Some(name) = v.as_str()
                                {
                                    address = name.to_owned();
                                } else if TERMINAL_FIELDS.contains(&k.as_str()) {
                                    patch.insert(k.clone(), v.clone());
                                }
                            }
                            if kind == EventKind::Status
                                && !data_obj.contains_key("status")
                                && data_obj.get("state").and_then(Value::as_str).is_some()
                            {
                                patch.insert("status".into(), Value::Object(data_obj.clone()));
                            }
                        }
                    }
                    Value::Null if kind == EventKind::Status => {
                        patch.insert("status".into(), Value::Null);
                    }
                    _ => {}
                },
                _ if TERMINAL_FIELDS.contains(&key.as_str()) => {
                    patch.insert(key.clone(), value.clone());
                }
                _ => {}
            }
        }

        if kind == EventKind::Finished && terminal.is_none() && !patch.contains_key("state") {
            patch.insert("state".into(), Value::String("finished".into()));
        }

        // A heartbeat or a `missed` notice concerns the subscription, and a
        // document change concerns a document: none of them names a terminal.
        if !matches!(
            kind,
            EventKind::Heartbeat | EventKind::Missed | EventKind::Doc
        ) {
            if address.is_empty() {
                return Err(EventError::MissingAddress(kind.as_str().to_owned()));
            }
            if let Some(machine) = object.get("machine").and_then(Value::as_str)
                && !machine.is_empty()
                && !address.contains('/')
            {
                address = format!("{machine}/{address}");
            }
        }
        Ok(Self {
            seq,
            kind,
            address,
            doc_name,
            terminal,
            patch,
        })
    }
}

/// Builds a snapshot from terminals the caller already decoded.
pub fn snapshot_from_terminals(
    terminals: Vec<Terminal>,
) -> Result<TerminalSnapshot, SnapshotError> {
    let mut snapshot = TerminalSnapshot::empty();
    for (index, terminal) in terminals.into_iter().enumerate() {
        if terminal.address.is_empty() {
            return Err(SnapshotError::MissingAddress(index));
        }
        if snapshot.index.contains_key(&terminal.address) {
            return Err(SnapshotError::DuplicateAddress(index, terminal.address));
        }
        snapshot
            .index
            .insert(terminal.address.clone(), snapshot.terminals.len());
        snapshot.terminals.push(terminal);
    }
    Ok(snapshot)
}

fn decode_terminals(result: &Value) -> Result<Vec<Terminal>, SnapshotError> {
    let object = result.as_object().ok_or(SnapshotError::NotAnObject)?;
    let terminals = object
        .get("terminals")
        .ok_or(SnapshotError::MissingTerminals)?;
    let terminals = terminals
        .as_array()
        .ok_or(SnapshotError::MissingTerminals)?;
    terminals
        .iter()
        .enumerate()
        .map(|(index, value)| {
            serde_json::from_value(value.clone())
                .map_err(|error| SnapshotError::MalformedTerminal(index, error.to_string()))
        })
        .collect()
}

/// Reads the result of `events.subscribe`: a sequence number and the
/// terminals matched at that point.
pub fn snapshot_from_subscribe(result: &Value) -> Result<TerminalSnapshot, SnapshotError> {
    let seq = result
        .as_object()
        .and_then(|object| object.get("seq"))
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let mut snapshot = snapshot_from_terminals(decode_terminals(result)?)?;
    snapshot.seq = seq;
    Ok(snapshot)
}

/// Reads the result of `terminal.list`: terminals, the machines they may be
/// on, and how many finished terminals were left out.
pub fn snapshot_from_list(result: &Value) -> Result<TerminalSnapshot, SnapshotError> {
    let mut snapshot = snapshot_from_terminals(decode_terminals(result)?)?;
    snapshot.machines = parse_embedded_machines(result)?;
    snapshot.hidden_finished = result
        .as_object()
        .and_then(|object| object.get("hidden_finished"))
        .and_then(Value::as_u64)
        .unwrap_or(0);
    Ok(snapshot)
}

impl TerminalSnapshot {
    /// A snapshot of a core with no terminals and no machines.
    #[must_use]
    pub const fn empty() -> Self {
        Self {
            seq: 0,
            terminals: Vec::new(),
            index: BTreeMap::new(),
            machines: Vec::new(),
            core: None,
            hidden_finished: 0,
        }
    }

    /// The sequence number events continue from.
    #[must_use]
    pub const fn seq(&self) -> u64 {
        self.seq
    }

    /// Every terminal, in the order the core listed them.
    #[must_use]
    pub fn terminals(&self) -> &[Terminal] {
        &self.terminals
    }

    #[must_use]
    pub fn terminal(&self, address: &str) -> Option<&Terminal> {
        self.index
            .get(address)
            .map(|&position| &self.terminals[position])
    }

    /// The machines this core has added. The core itself is not among them.
    #[must_use]
    pub fn machines(&self) -> &[MachineInfo] {
        &self.machines
    }

    #[must_use]
    pub fn machine(&self, name: &str) -> Option<&MachineInfo> {
        self.machines.iter().find(|machine| machine.name == name)
    }

    /// The core itself, when the handshake result was installed.
    #[must_use]
    pub fn core(&self) -> Option<&CoreInfo> {
        self.core.as_ref()
    }

    /// How many finished terminals `terminal.list` left out.
    #[must_use]
    pub const fn hidden_finished(&self) -> u64 {
        self.hidden_finished
    }

    #[must_use]
    pub fn contains(&self, address: &str) -> bool {
        self.index.contains_key(address)
    }

    /// Whether the terminal exists and its program still runs.
    #[must_use]
    pub fn is_live(&self, address: &str) -> bool {
        self.terminal(address).is_some_and(Terminal::is_live)
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.terminals.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.terminals.is_empty()
    }

    pub fn addresses(&self) -> impl Iterator<Item = &str> {
        self.terminals
            .iter()
            .map(|terminal| terminal.address.as_str())
    }

    pub fn live_addresses(&self) -> impl Iterator<Item = &str> {
        self.terminals
            .iter()
            .filter(|terminal| terminal.is_live())
            .map(|terminal| terminal.address.as_str())
    }

    /// The terminal's status word in lower case, or `""` when it is unknown
    /// or its program never reported one.
    #[must_use]
    pub fn status_word(&self, address: &str) -> &str {
        self.terminal(address)
            .and_then(|terminal| terminal.status.as_ref())
            .map_or("", |status| status.state.as_str())
    }

    #[must_use]
    pub fn with_machines(mut self, machines: Vec<MachineInfo>) -> Self {
        self.machines = machines;
        self
    }

    #[must_use]
    pub fn with_core(mut self, core: CoreInfo) -> Self {
        self.core = Some(core);
        self
    }

    /// Inserts or replaces a terminal. Returns whether the facts changed.
    pub fn upsert(&mut self, terminal: Terminal) -> bool {
        match self.index.get(&terminal.address) {
            Some(&position) => {
                if self.terminals[position] == terminal {
                    return false;
                }
                self.terminals[position] = terminal;
                true
            }
            None => {
                self.index
                    .insert(terminal.address.clone(), self.terminals.len());
                self.terminals.push(terminal);
                true
            }
        }
    }

    /// Removes a terminal. Returns it when it was there.
    pub fn remove(&mut self, address: &str) -> Option<Terminal> {
        let position = self.index.get(address).copied()?;
        self.index.clear();
        let removed = self.terminals.remove(position);
        for (index, terminal) in self.terminals.iter().enumerate() {
            self.index.insert(terminal.address.clone(), index);
        }
        Some(removed)
    }

    /// Keeps only the terminals for which `keep` returns `true`.
    pub fn retain(&mut self, mut keep: impl FnMut(&Terminal) -> bool) {
        self.terminals.retain(|terminal| keep(terminal));
        self.index.clear();
        for (index, terminal) in self.terminals.iter().enumerate() {
            self.index.insert(terminal.address.clone(), index);
        }
    }

    /// Replaces the given fields of a terminal, or creates it from them when
    /// it is new. A patch cannot change a terminal's address.
    pub fn patch(
        &mut self,
        address: &str,
        fields: &Map<String, Value>,
    ) -> Result<bool, SnapshotError> {
        let base = match self.terminal(address) {
            Some(terminal) => serde_json::to_value(terminal).expect("a terminal always serializes"),
            None => {
                serde_json::to_value(Terminal::live(address)).expect("a terminal always serializes")
            }
        };
        let Value::Object(mut merged) = base else {
            unreachable!("a terminal serializes to an object")
        };
        for (key, value) in fields {
            merged.insert(key.clone(), value.clone());
        }
        merged.insert("address".into(), Value::String(address.to_owned()));
        let patched = serde_json::from_value(Value::Object(merged))
            .map_err(|error| SnapshotError::MalformedTerminal(0, error.to_string()))?;
        Ok(self.upsert(patched))
    }

    /// Folds one change into the snapshot.
    ///
    /// An event whose sequence number is not above the snapshot's is dropped:
    /// after a `missed`, the core's fresh snapshot is the truth, and events
    /// older than it only repeat or undo it.
    pub fn apply(&mut self, event: &Event) -> ApplyOutcome {
        if event.kind == EventKind::Missed {
            return ApplyOutcome::Missed;
        }
        if event.seq.is_some_and(|seq| seq <= self.seq) {
            return ApplyOutcome::Stale;
        }
        if let Some(seq) = event.seq {
            self.seq = seq;
        }
        if matches!(event.kind, EventKind::Heartbeat | EventKind::Doc) {
            return ApplyOutcome::Unchanged;
        }
        let changed = if event.kind == EventKind::Removed {
            self.remove(&event.address).is_some()
        } else {
            match (&event.terminal, self.terminal(&event.address).is_some()) {
                (Some(terminal), _) => self.upsert(terminal.clone()),
                (None, true) if !event.patch.is_empty() => self
                    .patch(&event.address, &event.patch)
                    .is_ok_and(|changed| changed),
                (None, false) if !event.patch.is_empty() => {
                    // A change to a terminal the snapshot has not met yet. The
                    // fields must amount to a terminal; if they do not, the
                    // next snapshot brings it.
                    self.patch(&event.address, &event.patch).unwrap_or(false)
                }
                _ => false,
            }
        };
        if changed {
            ApplyOutcome::Changed
        } else {
            ApplyOutcome::Unchanged
        }
    }
}

/// What the state connection last published to the window.
///
/// A publication is either a status (connecting, resyncing, failed) or a
/// status with a new snapshot. A status alone keeps the last snapshot, so the
/// window stays interactive while a routine refresh is in flight.
#[derive(Debug, Clone, PartialEq)]
pub struct Publication {
    pub target: TargetId,
    pub epoch: Epoch,
    /// How many snapshots this client has installed. It does not move on a
    /// status-only publication.
    pub revision: SnapshotRevision,
    pub state: SessionState,
    /// Whether the snapshot may be out of date. True in every state but
    /// [`SessionState::Ready`].
    pub stale: bool,
    pub error: String,
    /// When the snapshot was installed.
    pub updated: Option<Instant>,
    /// The last confirmed snapshot, if one has arrived on this target.
    pub snapshot: Option<Arc<TerminalSnapshot>>,
}

impl Publication {
    /// The publication a window starts from: nothing received, everything
    /// stale.
    #[must_use]
    pub fn new(target: TargetId) -> Self {
        Self {
            target,
            epoch: Epoch::default(),
            revision: SnapshotRevision::default(),
            state: SessionState::Disconnected,
            stale: true,
            error: String::new(),
            updated: None,
            snapshot: None,
        }
    }

    /// Publishes a connection status. The last snapshot stays installed so
    /// the window can keep showing it, marked stale.
    pub fn publish(&mut self, epoch: Epoch, state: SessionState, error: impl Into<String>) {
        self.epoch = epoch;
        self.state = state;
        self.stale = state != SessionState::Ready;
        self.error = error.into();
    }

    /// Installs a confirmed snapshot and declares the session ready.
    pub fn install(&mut self, epoch: Epoch, snapshot: Arc<TerminalSnapshot>) {
        self.publish(epoch, SessionState::Ready, "");
        self.snapshot = Some(snapshot);
        self.revision = self.revision.next();
        self.updated = Some(Instant::now());
    }

    /// Forgets the snapshot but keeps the revision: switching to another
    /// target must not make old work look new.
    pub fn drop_snapshot(&mut self) {
        self.snapshot = None;
    }

    /// Whether the session can be acted on right now.
    #[must_use]
    pub fn is_ready(&self) -> bool {
        self.state.is_ready() && !self.stale && self.snapshot.is_some()
    }

    /// Whether a state-changing request stamped for this connection may
    /// still be sent: the session is ready, and it is the same target on the
    /// same connection. The view revision is not compared.
    pub fn accepts(&self, stamp: Stamp) -> Result<(), Stale> {
        if stamp.target != self.target {
            return Err(Stale::TargetChanged);
        }
        if stamp.epoch != self.epoch {
            return Err(Stale::EpochChanged);
        }
        if !self.is_ready() {
            return Err(Stale::NotReady);
        }
        Ok(())
    }

    /// [`Self::accepts`], plus the requirement that the terminal is still
    /// known to the session and its program still runs.
    pub fn accepts_terminal(&self, stamp: Stamp, address: &str) -> Result<(), Stale> {
        self.accepts(stamp)?;
        match self
            .snapshot
            .as_deref()
            .and_then(|snapshot| snapshot.terminal(address))
        {
            None => Err(Stale::UnknownTerminal(address.to_owned())),
            Some(terminal) if !terminal.is_live() => Err(Stale::TerminalGone(address.to_owned())),
            Some(_) => Ok(()),
        }
    }

    /// A terminal's status word in lower case, or `""`.
    #[must_use]
    pub fn status_word(&self, address: &str) -> &str {
        self.snapshot
            .as_deref()
            .map_or("", |snapshot| snapshot.status_word(address))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::status::{ProgramState, ProgramStatus};

    fn terminal(address: &str, state: &str) -> Value {
        serde_json::json!({"address": address, "labels": {}, "argv": [], "cwd": "/repo", "state": state, "created_ms": 1, "screen": "exact", "cols": 80, "rows": 24})
    }

    fn subscribe(terminals: Vec<Value>) -> TerminalSnapshot {
        snapshot_from_subscribe(
            &serde_json::json!({"seq": 41, "terminals": terminals, "channel": 3}),
        )
        .unwrap()
    }

    #[test]
    fn a_subscription_snapshot_keeps_order_and_sequence() {
        let snapshot = subscribe(vec![
            terminal("t2", "live"),
            terminal("t1", "live"),
            terminal("rohan/t1", "live"),
        ]);
        assert_eq!(snapshot.seq(), 41);
        assert_eq!(
            snapshot.addresses().collect::<Vec<_>>(),
            vec!["t2", "t1", "rohan/t1"]
        );
        assert!(snapshot.contains("t1"));
        assert!(snapshot.contains("rohan/t1"));
        assert!(!snapshot.contains("t3"));
        assert_eq!(snapshot.len(), 3);
        assert_eq!(snapshot.terminal("t3"), None);
        assert_eq!(snapshot.terminal("rohan/t1").unwrap().local_address(), "t1");
    }

    #[test]
    fn a_list_snapshot_carries_machines_and_the_hidden_count() {
        let result = serde_json::json!({
            "terminals": [terminal("t1", "live")],
            "hidden_finished": 4,
            "machines": [{"name": "rohan", "target": "vps", "id": "c", "host": "h", "version": "1", "state": "connected"}]
        });
        let snapshot = snapshot_from_list(&result).unwrap();
        assert_eq!(snapshot.seq(), 0);
        assert_eq!(snapshot.hidden_finished(), 4);
        assert_eq!(
            snapshot
                .machine("rohan")
                .map(|machine| machine.name.as_str()),
            Some("rohan")
        );
        assert_eq!(
            snapshot_from_list(&serde_json::json!({"terminals": []}))
                .unwrap()
                .hidden_finished(),
            0
        );
    }

    #[test]
    fn incomplete_identity_is_rejected() {
        assert_eq!(
            snapshot_from_subscribe(&serde_json::json!(7)).unwrap_err(),
            SnapshotError::NotAnObject
        );
        assert_eq!(
            snapshot_from_subscribe(&serde_json::json!({"seq": 1})).unwrap_err(),
            SnapshotError::MissingTerminals
        );
        assert_eq!(
            snapshot_from_subscribe(&serde_json::json!({"seq": 1, "terminals": {}})).unwrap_err(),
            SnapshotError::MissingTerminals
        );
        assert_eq!(
            snapshot_from_subscribe(
                &serde_json::json!({"terminals": [serde_json::json!({"state": "live"})]})
            )
            .unwrap_err(),
            SnapshotError::MalformedTerminal(0, "missing field `address`".into())
        );
        assert_eq!(
            snapshot_from_subscribe(&serde_json::json!({"terminals": [terminal("", "live")]}))
                .unwrap_err(),
            SnapshotError::MissingAddress(0)
        );
        assert_eq!(
            snapshot_from_subscribe(
                &serde_json::json!({"terminals": [terminal("t1", "live"), terminal("t1", "live")]})
            )
            .unwrap_err(),
            SnapshotError::DuplicateAddress(1, "t1".into())
        );
        let error =
            snapshot_from_list(&serde_json::json!({"terminals": [], "machines": "x"})).unwrap_err();
        assert!(matches!(error, SnapshotError::Machine(_)), "{error}");
    }

    #[test]
    fn upsert_replaces_in_place_and_appends_new_terminals() {
        let mut snapshot = subscribe(vec![terminal("t1", "live"), terminal("t2", "live")]);
        assert!(
            !snapshot.upsert(snapshot.terminal("t1").cloned().unwrap()),
            "identical facts are not a change"
        );

        let mut finished = snapshot.terminal("t2").cloned().unwrap();
        finished.state = "finished".into();
        assert!(snapshot.upsert(finished));
        assert_eq!(
            snapshot.addresses().collect::<Vec<_>>(),
            vec!["t1", "t2"],
            "order is kept"
        );
        assert!(!snapshot.is_live("t2"));
        assert!(
            snapshot.contains("t2"),
            "a finished terminal is still known until it is removed"
        );

        assert!(snapshot.upsert(Terminal::live("t3")));
        assert_eq!(
            snapshot.addresses().collect::<Vec<_>>(),
            vec!["t1", "t2", "t3"]
        );
    }

    #[test]
    fn remove_and_retain_rebuild_the_index() {
        let mut snapshot = subscribe(vec![
            terminal("t1", "live"),
            terminal("t2", "live"),
            terminal("t3", "live"),
        ]);
        assert_eq!(snapshot.remove("t2").map(|t| t.address), Some("t2".into()));
        assert_eq!(snapshot.remove("t2"), None);
        assert_eq!(
            snapshot.terminal("t3").map(Terminal::local_address),
            Some("t3")
        );
        assert_eq!(
            snapshot.terminal("t1").map(Terminal::local_address),
            Some("t1")
        );

        snapshot.retain(|terminal| terminal.address != "t3");
        assert_eq!(snapshot.addresses().collect::<Vec<_>>(), vec!["t1"]);
        assert!(snapshot.upsert(Terminal::live("t9")));
        assert_eq!(
            snapshot.terminal("t9").map(Terminal::local_address),
            Some("t9")
        );
    }

    #[test]
    fn a_patch_changes_only_the_given_fields() {
        let mut snapshot = subscribe(vec![terminal("t1", "live")]);
        let fields: Map<String, Value> =
            serde_json::json!({"status": {"state": "blocked"}, "turn": 3, "title": "Fix bug"})
                .as_object()
                .cloned()
                .unwrap();
        assert!(snapshot.patch("t1", &fields).unwrap());
        let terminal = snapshot.terminal("t1").unwrap();
        assert_eq!(terminal.program_state(), Some(ProgramState::Blocked));
        assert_eq!(terminal.turn, 3);
        assert_eq!(terminal.title, "Fix bug");
        assert_eq!(terminal.cwd, "/repo", "fields that were not sent are kept");
        assert!(terminal.is_live());

        let clear: Map<String, Value> = serde_json::json!({"status": null})
            .as_object()
            .cloned()
            .unwrap();
        assert!(snapshot.patch("t1", &clear).unwrap());
        assert_eq!(snapshot.terminal("t1").unwrap().status, None);
    }

    #[test]
    fn a_patch_cannot_redirect_a_terminal() {
        let mut snapshot = subscribe(vec![terminal("t1", "live")]);
        let fields: Map<String, Value> = serde_json::json!({"address": "t2", "title": "x"})
            .as_object()
            .cloned()
            .unwrap();
        assert!(snapshot.patch("t1", &fields).unwrap());
        assert!(snapshot.contains("t1"));
        assert!(!snapshot.contains("t2"));
        assert_eq!(snapshot.terminal("t1").unwrap().title, "x");
    }

    #[test]
    fn a_malformed_patch_leaves_the_terminal_untouched() {
        let mut snapshot = subscribe(vec![terminal("t1", "live")]);
        let before = snapshot.clone();
        let fields: Map<String, Value> = serde_json::json!({"cols": "wide"})
            .as_object()
            .cloned()
            .unwrap();
        assert_eq!(
            snapshot.patch("t1", &fields).unwrap_err(),
            SnapshotError::MalformedTerminal(
                0,
                "invalid type: string \"wide\", expected u16".into()
            )
        );
        assert_eq!(snapshot, before);
    }

    fn event(json: Value) -> Event {
        Event::parse(&json).unwrap()
    }

    #[test]
    fn events_parse_in_both_shapes() {
        let bare = event(
            serde_json::json!({"seq": 5, "event": "status", "terminal": "t7", "status": {"state": "blocked"}}),
        );
        assert_eq!(bare.seq, Some(5));
        assert_eq!(bare.kind, EventKind::Status);
        assert_eq!(bare.address, "t7");
        assert_eq!(bare.terminal, None);
        assert_eq!(bare.patch.len(), 1);

        let wrapped = event(
            serde_json::json!({"jsonrpc": "2.0", "method": "event", "params": {"seq": 6, "event": "removed", "terminal": "t7"}}),
        );
        assert_eq!(wrapped.kind, EventKind::Removed);
        assert_eq!(wrapped.address, "t7");
        assert!(
            wrapped.patch.is_empty(),
            "event keys are not mistaken for terminal fields"
        );

        let heartbeat = event(serde_json::json!({"method": "heartbeat", "params": {"seq": 7}}));
        assert_eq!(heartbeat.kind, EventKind::Heartbeat);
        assert_eq!(heartbeat.seq, Some(7));
    }

    #[test]
    fn an_event_qualifies_a_bare_address_with_its_machine() {
        let remote = event(
            serde_json::json!({"seq": 1, "event": "title", "machine": "rohan", "terminal": "t7", "title": "build"}),
        );
        assert_eq!(remote.address, "rohan/t7");
        let qualified = event(
            serde_json::json!({"seq": 1, "event": "title", "machine": "rohan", "address": "other/t7", "title": "build"}),
        );
        assert_eq!(
            qualified.address, "other/t7",
            "an already qualified address is left alone"
        );
        let bare_machine =
            event(serde_json::json!({"seq": 1, "event": "title", "machine": "", "terminal": "t7"}));
        assert_eq!(bare_machine.address, "t7");
    }

    #[test]
    fn an_event_with_complete_facts_carries_a_terminal() {
        let parsed = event(
            serde_json::json!({"seq": 2, "event": "created", "terminal": terminal("t1", "live")}),
        );
        assert_eq!(parsed.kind, EventKind::Created);
        assert_eq!(parsed.address, "t1");
        assert_eq!(
            parsed.terminal.as_ref().map(Terminal::local_address),
            Some("t1")
        );
        assert!(parsed.patch.is_empty());
    }

    #[test]
    fn events_that_name_nothing_are_rejected_unless_they_need_no_terminal() {
        assert_eq!(
            Event::parse(&serde_json::json!(1)).unwrap_err(),
            EventError::NotAnObject
        );
        assert_eq!(
            Event::parse(&serde_json::json!({"seq": 1, "terminal": "t1"})).unwrap_err(),
            EventError::MissingKind
        );
        assert_eq!(
            Event::parse(&serde_json::json!({"seq": 1, "event": "status"})).unwrap_err(),
            EventError::MissingAddress("status".into())
        );
        assert_eq!(
            Event::parse(&serde_json::json!({"event": "created", "terminal": {"state": "live"}}))
                .unwrap_err(),
            EventError::MalformedTerminal("missing field `address`".into())
        );
        assert_eq!(
            Event::parse(&serde_json::json!({"method": "event", "params": 4})).unwrap_err(),
            EventError::NotAnObject
        );
        assert_eq!(
            event(serde_json::json!({"event": "heartbeat"})).kind,
            EventKind::Heartbeat
        );
        assert_eq!(
            event(serde_json::json!({"event": "missed"})).kind,
            EventKind::Missed
        );
    }

    #[test]
    fn every_documented_kind_round_trips_and_unknown_kinds_are_kept() {
        for word in [
            "created",
            "lost",
            "restarted",
            "keep",
            "finished",
            "removed",
            "status",
            "turn",
            "title",
            "labels",
            "size",
            "doc",
        ] {
            let parsed = event(serde_json::json!({"event": word, "terminal": "t1"}));
            assert_eq!(parsed.kind.as_str(), word);
            assert_eq!(parsed.address, "t1");
        }
        let other = EventKind::parse("teleported");
        assert_eq!(other.as_str(), "teleported");
    }

    #[test]
    fn a_full_facts_event_replaces_the_terminal() {
        let mut snapshot = subscribe(vec![terminal("t1", "live")]);
        let mut finished = serde_json::to_value(terminal("t1", "finished")).unwrap();
        finished["title"] = Value::String("done".into());
        assert_eq!(
            snapshot.apply(&event(
                serde_json::json!({"seq": 42, "event": "finished", "terminal": finished})
            )),
            ApplyOutcome::Changed
        );
        assert!(!snapshot.is_live("t1"));
        assert_eq!(snapshot.terminal("t1").unwrap().title, "done");
        assert_eq!(snapshot.seq(), 42);
    }

    #[test]
    fn a_patch_event_updates_fields_of_a_known_terminal() {
        let mut snapshot = subscribe(vec![terminal("t1", "live"), terminal("t2", "live")]);
        let change = event(
            serde_json::json!({"seq": 42, "event": "status", "terminal": "t2", "status": {"state": "working"}}),
        );
        assert_eq!(snapshot.apply(&change), ApplyOutcome::Changed);
        assert_eq!(snapshot.status_word("t2"), "working");
        assert_eq!(snapshot.status_word("t1"), "");

        let same_again = event(
            serde_json::json!({"seq": 43, "event": "status", "terminal": "t2", "status": {"state": "working"}}),
        );
        assert_eq!(
            snapshot.apply(&same_again),
            ApplyOutcome::Unchanged,
            "the same fact twice is not a change"
        );
        assert_eq!(snapshot.seq(), 43, "the sequence still advances");
    }

    #[test]
    fn a_patch_event_for_a_new_terminal_creates_it_when_the_fields_are_enough() {
        let mut snapshot = subscribe(vec![]);
        let fields = terminal("t9", "live");
        let change = Event {
            seq: Some(42),
            kind: EventKind::Created,
            address: "t9".into(),
            doc_name: None,
            terminal: None,
            patch: fields.as_object().cloned().unwrap(),
        };
        assert_eq!(snapshot.apply(&change), ApplyOutcome::Changed);
        assert!(snapshot.contains("t9"));
    }

    #[test]
    fn an_event_without_facts_changes_nothing() {
        let mut snapshot = subscribe(vec![terminal("t1", "live")]);
        let before = snapshot.clone();
        let bare = event(serde_json::json!({"seq": 50, "event": "status", "terminal": "t1"}));
        assert_eq!(snapshot.apply(&bare), ApplyOutcome::Unchanged);
        assert_eq!(
            snapshot.terminals(),
            before.terminals(),
            "the facts are untouched (the sequence still advances)"
        );
    }

    #[test]
    fn a_removed_event_takes_the_terminal_away() {
        let mut snapshot = subscribe(vec![terminal("t1", "live"), terminal("t2", "live")]);
        assert_eq!(
            snapshot.apply(&event(
                serde_json::json!({"seq": 43, "event": "removed", "terminal": "t1"})
            )),
            ApplyOutcome::Changed
        );
        assert_eq!(snapshot.addresses().collect::<Vec<_>>(), vec!["t2"]);
        assert_eq!(
            snapshot.apply(&event(
                serde_json::json!({"seq": 44, "event": "removed", "terminal": "t1"})
            )),
            ApplyOutcome::Unchanged
        );
    }

    #[test]
    fn heartbeats_and_doc_events_change_nothing() {
        let mut snapshot = subscribe(vec![terminal("t1", "live")]);
        assert_eq!(
            snapshot.apply(&event(serde_json::json!({"seq": 45, "event": "heartbeat"}))),
            ApplyOutcome::Unchanged
        );
        assert_eq!(
            snapshot.apply(&event(
                serde_json::json!({"seq": 46, "event": "doc", "name": "herdr-ui.state"})
            )),
            ApplyOutcome::Unchanged
        );
        assert_eq!(snapshot.seq(), 46);
    }

    #[test]
    fn a_missed_event_asks_for_a_fresh_snapshot() {
        let mut snapshot = subscribe(vec![terminal("t1", "live")]);
        assert_eq!(
            snapshot.apply(&event(serde_json::json!({"event": "missed", "seq": 90}))),
            ApplyOutcome::Missed
        );
        assert_eq!(
            snapshot.seq(),
            41,
            "a missed notice does not move the sequence; the snapshot that follows does"
        );
    }

    #[test]
    fn events_at_or_below_the_sequence_are_stale() {
        let mut snapshot = subscribe(vec![terminal("t1", "live")]);
        let below = event(serde_json::json!({"seq": 40, "event": "removed", "terminal": "t1"}));
        assert_eq!(snapshot.apply(&below), ApplyOutcome::Stale);
        let equal = event(serde_json::json!({"seq": 41, "event": "removed", "terminal": "t1"}));
        assert_eq!(snapshot.apply(&equal), ApplyOutcome::Stale);
        assert!(snapshot.contains("t1"), "a stale event is not folded in");
    }

    #[test]
    fn an_event_without_a_sequence_is_always_folded_in() {
        let mut snapshot = subscribe(vec![terminal("t1", "live")]);
        let change = Event {
            seq: None,
            kind: EventKind::Status,
            address: "t1".into(),
            doc_name: None,
            terminal: None,
            patch: serde_json::json!({"status": {"state": "done"}})
                .as_object()
                .cloned()
                .unwrap(),
        };
        assert_eq!(snapshot.apply(&change), ApplyOutcome::Changed);
        assert_eq!(snapshot.status_word("t1"), "done");
    }

    #[test]
    fn an_event_without_a_sequence_never_counts_as_stale() {
        let mut snapshot = TerminalSnapshot::empty();
        let at = |seq, title: &str| {
            event(
                serde_json::json!({"seq": seq, "event": "title", "terminal": "t1", "title": title}),
            )
        };
        assert_eq!(
            snapshot.apply(&at(10, "later")),
            ApplyOutcome::Changed,
            "enough fields create the terminal"
        );
        assert_eq!(
            snapshot
                .terminal("t1")
                .map(|terminal| terminal.title.as_str()),
            Some("later")
        );
        assert_eq!(snapshot.seq(), 10);
        assert_eq!(
            snapshot.apply(&at(5, "earlier")),
            ApplyOutcome::Stale,
            "the sequence never moves backwards"
        );
        assert_eq!(
            snapshot
                .terminal("t1")
                .map(|terminal| terminal.title.as_str()),
            Some("later")
        );

        let unsequenced = Event {
            seq: None,
            kind: EventKind::Title,
            address: "t1".into(),
            doc_name: None,
            terminal: None,
            patch: serde_json::json!({"title": "unsequenced"})
                .as_object()
                .cloned()
                .unwrap(),
        };
        assert_eq!(
            snapshot.apply(&unsequenced),
            ApplyOutcome::Changed,
            "an event the core did not number is folded in"
        );
        assert_eq!(
            snapshot
                .terminal("t1")
                .map(|terminal| terminal.title.as_str()),
            Some("unsequenced")
        );
        assert_eq!(snapshot.seq(), 10, "and leaves the sequence alone");
    }

    fn ready(publication: &mut Publication, snapshot: TerminalSnapshot) {
        publication.install(Epoch(1), Arc::new(snapshot));
    }

    #[test]
    fn a_publication_starts_stale_and_becomes_ready_with_a_snapshot() {
        let mut publication = Publication::new(TargetId(1));
        assert_eq!(publication.state, SessionState::Disconnected);
        assert!(publication.stale);
        assert!(!publication.is_ready());
        assert_eq!(publication.revision, SnapshotRevision(0));

        publication.publish(Epoch(1), SessionState::Connecting, "");
        assert_eq!(publication.state, SessionState::Connecting);
        assert!(publication.stale);
        assert!(!publication.is_ready());

        ready(&mut publication, subscribe(vec![terminal("t1", "live")]));
        assert!(publication.is_ready());
        assert!(!publication.stale);
        assert_eq!(publication.revision, SnapshotRevision(1));
        assert!(publication.updated.is_some());
    }

    #[test]
    fn a_status_keeps_the_last_snapshot_so_the_window_stays_usable() {
        let mut publication = Publication::new(TargetId(1));
        ready(&mut publication, subscribe(vec![terminal("t1", "live")]));
        let revision = publication.revision;

        publication.publish(Epoch(1), SessionState::Resyncing, "");
        assert!(publication.stale);
        assert_eq!(publication.state, SessionState::Resyncing);
        assert!(!publication.is_ready());
        assert_eq!(
            publication.revision, revision,
            "a status is not a new snapshot"
        );
        assert!(
            publication
                .snapshot
                .as_deref()
                .is_some_and(|snapshot| snapshot.contains("t1"))
        );
    }

    #[test]
    fn dropping_the_snapshot_keeps_the_revision() {
        let mut publication = Publication::new(TargetId(1));
        ready(&mut publication, subscribe(vec![terminal("t1", "live")]));
        publication.drop_snapshot();
        assert!(publication.snapshot.is_none());
        assert_eq!(publication.revision, SnapshotRevision(1));
        assert!(!publication.is_ready());
    }

    #[test]
    fn acceptance_requires_the_same_target_connection_and_a_ready_session() {
        let mut publication = Publication::new(TargetId(1));
        let stamp = Stamp {
            target: TargetId(1),
            epoch: Epoch(1),
            view: Default::default(),
        };
        assert_eq!(
            publication.accepts(Stamp {
                epoch: Epoch::default(),
                ..stamp
            }),
            Err(Stale::NotReady),
            "nothing has arrived on this connection yet"
        );

        ready(
            &mut publication,
            subscribe(vec![terminal("t1", "live"), terminal("t2", "finished")]),
        );
        assert_eq!(publication.accepts(stamp), Ok(()));
        assert_eq!(
            publication.accepts(Stamp {
                target: TargetId(2),
                ..stamp
            }),
            Err(Stale::TargetChanged)
        );
        assert_eq!(
            publication.accepts(Stamp {
                epoch: Epoch(2),
                ..stamp
            }),
            Err(Stale::EpochChanged)
        );

        assert_eq!(publication.accepts_terminal(stamp, "t1"), Ok(()));
        assert_eq!(
            publication.accepts_terminal(stamp, "t9"),
            Err(Stale::UnknownTerminal("t9".into()))
        );
        assert_eq!(
            publication.accepts_terminal(stamp, "t2"),
            Err(Stale::TerminalGone("t2".into()))
        );
        assert_eq!(
            publication.accepts_terminal(
                Stamp {
                    target: TargetId(9),
                    ..stamp
                },
                "t9"
            ),
            Err(Stale::TargetChanged)
        );
    }

    #[test]
    fn a_snapshot_round_trips_its_status_words() {
        let mut snapshot = subscribe(vec![terminal("t1", "live")]);
        assert_eq!(snapshot.status_word("t1"), "");
        assert_eq!(snapshot.status_word("missing"), "");
        snapshot.upsert(Terminal {
            status: Some(ProgramStatus {
                state: "BLOCKED".into(),
                ..ProgramStatus::default()
            }),
            ..Terminal::live("t2")
        });
        assert_eq!(
            snapshot.status_word("t2"),
            "BLOCKED",
            "the program's own word is kept"
        );
        assert!(
            snapshot.terminal("t2").unwrap().needs_attention(),
            "classification ignores case"
        );
    }

    #[test]
    fn hc_0_1_23_nested_data_events_apply_cleanly() {
        let mut snapshot = TerminalSnapshot::empty();

        let created = event(serde_json::json!({
            "type": "created",
            "seq": 2,
            "terminal": "t1",
            "data": {
                "address": "t1",
                "argv": ["/bin/echo", "hi"],
                "cols": 200,
                "created_ms": 1797311643802u64,
                "cwd": "/tmp",
                "state": "live",
                "rows": 120,
                "screen": "exact",
                "title": "",
                "turn": 0
            }
        }));
        assert_eq!(snapshot.apply(&created), ApplyOutcome::Changed);
        assert!(snapshot.is_live("t1"));
        assert_eq!(snapshot.terminal("t1").unwrap().cwd, "/tmp");

        let status = event(serde_json::json!({
            "type": "status",
            "seq": 3,
            "terminal": "t1",
            "data": {
                "state": "working",
                "app": "codex",
                "msg": "running"
            }
        }));
        assert_eq!(snapshot.apply(&status), ApplyOutcome::Changed);
        assert_eq!(snapshot.status_word("t1"), "working");
        assert!(snapshot.terminal("t1").unwrap().is_working());

        let title = event(serde_json::json!({
            "type": "title",
            "seq": 4,
            "terminal": "t1",
            "data": { "title": "building" }
        }));
        assert_eq!(snapshot.apply(&title), ApplyOutcome::Changed);
        assert_eq!(snapshot.terminal("t1").unwrap().title, "building");

        let finished = event(serde_json::json!({
            "type": "finished",
            "seq": 5,
            "terminal": "t1",
            "data": {
                "exit_code": 0,
                "finished_ms": 1797311643878u64,
                "reason": "exited",
                "signal": null
            }
        }));
        assert_eq!(snapshot.apply(&finished), ApplyOutcome::Changed);
        assert!(!snapshot.is_live("t1"));
        assert_eq!(snapshot.terminal("t1").unwrap().exit_code, Some(0));
        assert_eq!(
            snapshot.terminal("t1").unwrap().reason.as_deref(),
            Some("exited")
        );

        let doc_ev = event(serde_json::json!({
            "type": "doc",
            "seq": 6,
            "data": {
                "name": "herdr-ui.state",
                "version": 1
            }
        }));
        assert_eq!(doc_ev.kind, EventKind::Doc);
        assert_eq!(doc_ev.doc_name.as_deref(), Some("herdr-ui.state"));
        assert_eq!(snapshot.apply(&doc_ev), ApplyOutcome::Unchanged);
        assert_eq!(snapshot.seq(), 6);
    }
}
