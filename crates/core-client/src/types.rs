//! Typed OpenRPC request/response and event models matching `reference/hc.openrpc.json`.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RpcErrorData {
    #[serde(default)]
    pub kind: Option<String>,
    #[serde(default)]
    pub hint: Option<String>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RpcError {
    pub code: i64,
    pub message: String,
    #[serde(default)]
    pub data: Option<RpcErrorData>,
}

impl RpcError {
    pub fn kind(&self) -> Option<&str> {
        self.data.as_ref().and_then(|d| d.kind.as_deref())
    }
}

impl std::fmt::Display for RpcError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if let Some(kind) = self.kind() {
            write!(f, "[{kind}] {}", self.message)
        } else {
            write!(f, "rpc error {}: {}", self.code, self.message)
        }
    }
}

impl std::error::Error for RpcError {}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CoreInfo {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct HolderInfo {
    pub pid: u32,
    pub instance: String,
    pub current: bool,
    pub terminals: usize,
}

fn deserialize_string_or_int<'de, D>(deserializer: D) -> Result<String, D::Error>
where
    D: serde::Deserializer<'de>,
{
    struct Visitor;
    impl<'de> serde::de::Visitor<'de> for Visitor {
        type Value = String;

        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("a string or integer")
        }

        fn visit_str<E: serde::de::Error>(self, v: &str) -> Result<Self::Value, E> {
            Ok(v.to_owned())
        }

        fn visit_string<E: serde::de::Error>(self, v: String) -> Result<Self::Value, E> {
            Ok(v)
        }

        fn visit_u64<E: serde::de::Error>(self, v: u64) -> Result<Self::Value, E> {
            Ok(v.to_string())
        }

        fn visit_i64<E: serde::de::Error>(self, v: i64) -> Result<Self::Value, E> {
            Ok(v.to_string())
        }
    }
    deserializer.deserialize_any(Visitor)
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct LoginSession {
    #[serde(deserialize_with = "deserialize_string_or_int")]
    pub id: String,
    #[serde(deserialize_with = "deserialize_string_or_int")]
    pub user: String,
    #[serde(default)]
    pub gui: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct HelloResult {
    pub generation: u64,
    pub version: String,
    pub core: CoreInfo,
    pub framed: bool,
    #[serde(default)]
    pub methods: Vec<String>,
    #[serde(default)]
    pub features: Vec<String>,
    #[serde(default)]
    pub keeps_running_after_logout: Option<bool>,
    #[serde(default)]
    pub logout_linger_user: Option<String>,
    #[serde(default)]
    pub login_session: Option<LoginSession>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct StatusResult {
    pub core: CoreInfo,
    pub version: String,
    pub pid: u32,
    pub uptime_ms: u64,
    #[serde(default)]
    pub holder: Option<HolderInfo>,
    #[serde(default)]
    pub holders: Vec<HolderInfo>,
    #[serde(default)]
    pub installed_by: Option<String>,
    #[serde(default)]
    pub keeps_running_after_logout: Option<bool>,
    #[serde(default)]
    pub logout_linger_user: Option<String>,
    pub live: usize,
    pub finished: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ProgramStatus {
    pub state: String,
    #[serde(default)]
    pub kind: Option<String>,
    #[serde(default)]
    pub progress: Option<u8>,
    #[serde(default)]
    pub app: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub msg: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Foreground {
    pub pid: u32,
    pub name: String,
    #[serde(default)]
    pub argv: Vec<String>,
    pub cwd: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct FirstMessage {
    pub sent: bool,
    #[serde(default)]
    pub started: Option<bool>,
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default)]
    pub turn: Option<u64>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct Display {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fg: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bg: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cursor: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cell: Option<[u32; 2]>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct TerminalRecord {
    pub address: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub labels: BTreeMap<String, String>,
    #[serde(default)]
    pub argv: Vec<String>,
    #[serde(default)]
    pub cwd: String,
    #[serde(default)]
    pub keep: bool,
    pub state: String,
    #[serde(default)]
    pub pid: Option<u32>,
    #[serde(default)]
    pub exit_code: Option<i32>,
    #[serde(default)]
    pub signal: Option<i32>,
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default)]
    pub created_ms: u64,
    #[serde(default)]
    pub finished_ms: Option<u64>,
    #[serde(default)]
    pub screen: String,
    #[serde(default)]
    pub cols: u16,
    #[serde(default)]
    pub rows: u16,
    #[serde(default)]
    pub identity: String,
    #[serde(default)]
    pub status: Option<ProgramStatus>,
    #[serde(default)]
    pub status_ms: Option<u64>,
    #[serde(default)]
    pub records: BTreeMap<String, ProgramStatus>,
    #[serde(default)]
    pub turn: u64,
    #[serde(default)]
    pub reported: bool,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub parent: Option<String>,
    #[serde(default)]
    pub notify: bool,
    #[serde(default)]
    pub die_with_parent: bool,
    #[serde(default)]
    pub rm: bool,
    #[serde(default)]
    pub template: Option<String>,
    #[serde(default)]
    pub first_message: Option<FirstMessage>,
    #[serde(default)]
    pub submit: Option<String>,
    #[serde(default)]
    pub stop: Option<String>,
    #[serde(default)]
    pub paste_gap_ms: Option<u64>,
    #[serde(default)]
    pub foreground: Option<Foreground>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ListResult {
    #[serde(default)]
    pub terminals: Vec<TerminalRecord>,
    #[serde(default)]
    pub hidden_finished: usize,
    #[serde(default)]
    pub machines: Vec<MachineView>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RunParams {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub argv: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub env: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub labels: BTreeMap<String, String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub on: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub caller: Option<String>,
    #[serde(default)]
    pub keep: bool,
    #[serde(default)]
    pub rm: bool,
    #[serde(default)]
    pub outlive_parent: bool,
    #[serde(default)]
    pub no_parent: bool,
    #[serde(default)]
    pub no_notify: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size: Option<InitialSize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub display: Option<Display>,
    #[serde(default)]
    pub wait: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub timeout: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct InitialSize {
    pub cols: u16,
    pub rows: u16,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct AttachParams {
    pub terminal: String,
    pub cols: u16,
    pub rows: u16,
    #[serde(default)]
    pub history: usize,
    #[serde(default)]
    pub observe: bool,
    #[serde(default = "default_true")]
    pub resize_notifications: bool,
    #[serde(default = "default_true")]
    pub size_control: bool,
    #[serde(default)]
    pub resumed: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub display: Option<Display>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub caller: Option<String>,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct AttachResult {
    pub channel: u32,
    pub terminal: TerminalRecord,
    #[serde(default)]
    pub resize_notifications: bool,
    #[serde(default)]
    pub automatic_input: bool,
    #[serde(default)]
    pub size_control: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SendResult {
    pub turn: u64,
    #[serde(default)]
    pub started: Option<bool>,
    #[serde(default)]
    pub status: Option<ProgramStatus>,
    #[serde(default)]
    pub wait: Option<WaitResult>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct WaitResult {
    #[serde(default)]
    pub terminal: Option<String>,
    pub ended: bool,
    pub reason: String,
    #[serde(default)]
    pub turn: Option<u64>,
    #[serde(default)]
    pub exit_code: Option<i32>,
    #[serde(default)]
    pub signal: Option<i32>,
    #[serde(default)]
    pub from: Option<String>,
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub children: Vec<Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ReadResult {
    pub text: String,
    pub complete: bool,
    pub how: String,
    #[serde(default)]
    pub why: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SubscribeResult {
    #[serde(default)]
    pub channel: Option<u32>,
    pub seq: u64,
    #[serde(default)]
    pub terminals: Vec<TerminalRecord>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct DocGetResult {
    pub value: Value,
    pub version: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DocSetResult {
    pub version: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TemplateInfo {
    pub name: String,
    pub description: String,
    pub command: String,
    #[serde(default)]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TemplatesResult {
    #[serde(default)]
    pub templates: Vec<TemplateInfo>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Machine {
    pub name: String,
    pub target: String,
    pub id: String,
    pub host: String,
    pub version: String,
    #[serde(default)]
    pub session: Option<String>,
    #[serde(default)]
    pub via: bool,
    #[serde(default)]
    pub temporary: bool,
    #[serde(default)]
    pub keeps_running_after_logout: Option<bool>,
    #[serde(default)]
    pub logout_linger_user: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct MachineView {
    pub name: String,
    pub target: String,
    pub id: String,
    pub host: String,
    pub version: String,
    pub state: String,
    #[serde(default)]
    pub why: Option<String>,
    #[serde(default)]
    pub session: Option<String>,
    #[serde(default)]
    pub via: bool,
    #[serde(default)]
    pub temporary: bool,
    #[serde(default)]
    pub network: bool,
    #[serde(default)]
    pub admin: Option<bool>,
    #[serde(default)]
    pub inbound: Option<String>,
    #[serde(default)]
    pub outbound: Option<String>,
    #[serde(default)]
    pub key: Option<String>,
    #[serde(default)]
    pub expires_at: Option<u64>,
    #[serde(default)]
    pub shadows_network: Option<String>,
    #[serde(default)]
    pub since_ms: Option<u64>,
    #[serde(default)]
    pub keeps_running_after_logout: Option<bool>,
    #[serde(default)]
    pub logout_linger_user: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct MachineListResult {
    #[serde(default)]
    pub machines: Vec<MachineView>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct NetworkShadowedMember {
    pub machine: String,
    pub member: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct NetworkStatusResult {
    pub joined: bool,
    #[serde(default)]
    pub admin: Option<bool>,
    #[serde(default)]
    pub network_id: Option<String>,
    #[serde(default)]
    pub cloud_url: Option<String>,
    #[serde(default)]
    pub own_key: Option<String>,
    #[serde(default)]
    pub own_name: Option<String>,
    #[serde(default)]
    pub mode: Option<String>,
    #[serde(default)]
    pub fingerprint: Option<String>,
    #[serde(default)]
    pub equivocated: bool,
    #[serde(default)]
    pub rev: Option<u64>,
    #[serde(default)]
    pub ticket_exp: Option<u64>,
    #[serde(default)]
    pub relay_state: Option<String>,
    #[serde(default)]
    pub sync_state: Option<String>,
    #[serde(default)]
    pub sync_error: Option<String>,
    #[serde(default)]
    pub members: Vec<NetworkMemberView>,
    #[serde(default)]
    pub relays: Vec<Value>,
    #[serde(default)]
    pub blocked: Vec<NetworkBlockedMember>,
    #[serde(default)]
    pub shadowed: Vec<NetworkShadowedMember>,
}

/// One device in the Iroh network as `network.status` reports it.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct NetworkMemberView {
    pub key: String,
    #[serde(default)]
    pub fingerprint: String,
    pub name: String,
    #[serde(default)]
    pub admin: bool,
    #[serde(default)]
    pub is_self: bool,
    #[serde(default)]
    pub blocked: bool,
    #[serde(default)]
    pub inbound: String,
    #[serde(default)]
    pub outbound: String,
    #[serde(default)]
    pub core_id: Option<String>,
    #[serde(default)]
    pub expires_at: Option<u64>,
}

/// A network device blocked locally on this core.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct NetworkBlockedMember {
    pub key: String,
    #[serde(default)]
    pub name: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct NetworkLoginStartResult {
    pub url: String,
    pub user_code: String,
    pub expires_in_secs: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct NetworkLoginWaitResult {
    pub network_id: String,
    pub name: String,
    pub cloud_url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct NetworkLoginCancelResult {
    pub cancelled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RelayEndpointView {
    pub url: String,
    #[serde(default)]
    pub qad_port: Option<u16>,
    #[serde(default)]
    pub ca_sha256: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct NetworkRelaysResult {
    pub relays: Vec<RelayEndpointView>,
    pub rev: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MachineAccessOptions {
    pub admin: Option<bool>,
    pub extend: Option<String>,
    pub inbound: Option<String>,
    pub outbound: Option<String>,
    pub no_expiry: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct NetworkAccessResult {
    pub key: String,
    pub name: String,
    pub admin: bool,
    pub inbound: String,
    pub outbound: String,
    pub rev: u64,
    #[serde(default)]
    pub expires_at: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct NetworkBlockResult {
    pub key: String,
    pub blocked: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct FileReadResult {
    pub text: String,
    pub first: u64,
    pub last: u64,
    pub lines: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct FileResult {
    pub path: String,
    pub bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Edit {
    pub old: String,
    pub new: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PutResult {
    pub path: String,
    pub bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct NetworkInviteResult {
    pub id: String,
    pub token: String,
    pub admin: bool,
    pub expires_at: u64,
    #[serde(default)]
    pub os_warning: Option<String>,
    #[serde(default)]
    pub qr_svg: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NetworkInviteCreateOptions {
    pub admin: bool,
    pub hidden: bool,
    pub inbound: Option<String>,
    pub outbound: Option<String>,
    pub ttl: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PendingInviteSummary {
    pub id: String,
    #[serde(default)]
    pub admin: bool,
    #[serde(default)]
    pub inbound: String,
    #[serde(default)]
    pub outbound: String,
    #[serde(default)]
    pub expires_at_policy: Option<u64>,
    #[serde(default, alias = "expires_at")]
    pub invite_expires_at: Option<u64>,
    #[serde(default)]
    pub joined: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct NetworkInviteListResult {
    #[serde(default)]
    pub invites: Vec<PendingInviteSummary>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ExecParams {
    pub on: Option<String>,
    pub argv: Vec<String>,
    pub line: Option<String>,
    pub cwd: Option<String>,
    pub env: BTreeMap<String, String>,
    pub input: Option<Vec<u8>>,
    pub timeout: Option<f64>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct SendParams {
    pub terminal: String,
    pub text: String,
    pub wait: bool,
    pub force: bool,
    pub if_status: Option<String>,
    pub timeout: Option<f64>,
    pub caller: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct KeysResult {
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub turn: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct InterruptResult {
    #[serde(default)]
    pub key: String,
    #[serde(default)]
    pub outcome: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ExecResult {
    #[serde(default, alias = "exit_code")]
    pub code: Option<i32>,
    #[serde(default)]
    pub ms: u64,
    #[serde(default)]
    pub signal: Option<i32>,
    #[serde(default)]
    pub stdout: String,
    #[serde(default)]
    pub stderr: String,
    #[serde(default)]
    pub timed_out: bool,
    #[serde(default)]
    pub truncated: bool,
}

impl ExecResult {
    pub fn stdout_bytes(&self) -> Result<Vec<u8>, base64::DecodeError> {
        use base64::Engine as _;
        base64::engine::general_purpose::STANDARD.decode(self.stdout.trim())
    }

    pub fn stderr_bytes(&self) -> Result<Vec<u8>, base64::DecodeError> {
        use base64::Engine as _;
        base64::engine::general_purpose::STANDARD.decode(self.stderr.trim())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CoreEvent {
    #[serde(default)]
    pub seq: Option<u64>,
    #[serde(rename = "type", default)]
    pub kind: String,
    #[serde(default)]
    pub terminal: Option<String>,
    #[serde(default)]
    pub data: Value,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum SubscriptionMessage {
    Event(CoreEvent),
    Heartbeat,
    Missed {
        seq: u64,
        terminals: Vec<TerminalRecord>,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_live_hc_0_1_23_machine_and_list_wire_shapes() {
        let json = serde_json::json!({
            "hidden_finished": 8,
            "machines": [
                {
                    "host": "lima-claude-cage-workspace-2c85e",
                    "id": "7b5beedf2a16f0e7fb5e0251794cebb2",
                    "keeps_running_after_logout": true,
                    "logout_linger_user": "cage",
                    "name": "cage",
                    "session": null,
                    "state": "connected",
                    "target": "ssh -a -T lima",
                    "temporary": false,
                    "version": "0.1.22",
                    "via": true,
                    "network": false,
                    "inbound": null,
                    "outbound": "all"
                }
            ],
            "terminals": []
        });
        let list: ListResult = serde_json::from_value(json).unwrap();
        assert_eq!(list.hidden_finished, 8);
        assert_eq!(list.machines.len(), 1);
        assert!(list.machines[0].via);
        assert!(!list.machines[0].network);
        assert_eq!(list.machines[0].outbound.as_deref(), Some("all"));
    }

    #[test]
    fn decodes_hc_0_1_23_attach_result_without_size_control() {
        let json = serde_json::json!({
            "automatic_input": true,
            "channel": 1,
            "resize_notifications": false,
            "terminal": {
                "address": "t1",
                "argv": ["/bin/sleep", "2"],
                "cols": 80,
                "rows": 24,
                "state": "live"
            }
        });
        let res: AttachResult = serde_json::from_value(json).unwrap();
        assert_eq!(res.channel, 1);
        assert!(res.automatic_input);
        assert!(!res.resize_notifications);
        assert!(!res.size_control);
    }

    #[test]
    fn decodes_network_login_and_file_shapes() {
        let start: NetworkLoginStartResult = serde_json::from_value(serde_json::json!({
            "url": "https://cloud.example/approve",
            "user_code": "ABCD-EFGH",
            "expires_in_secs": 600
        }))
        .unwrap();
        assert_eq!(start.user_code, "ABCD-EFGH");
        let read: FileReadResult = serde_json::from_value(serde_json::json!({
            "text": "a\nb\n", "first": 1, "last": 2, "lines": 2
        }))
        .unwrap();
        assert_eq!(read.lines, 2);
        let relays: NetworkRelaysResult = serde_json::from_value(serde_json::json!({
            "relays": [{"url": "https://relay.example"}], "rev": 3
        }))
        .unwrap();
        assert_eq!(relays.relays[0].qad_port, None);
        let status: NetworkStatusResult = serde_json::from_value(serde_json::json!({
            "joined": true,
            "admin": true,
            "members": [{
                "key": "abc", "fingerprint": "aabb", "name": "laptop",
                "admin": false, "is_self": false, "blocked": false,
                "inbound": "everyone", "outbound": "everyone"
            }],
            "blocked": [{"key": "def", "name": "old-phone"}]
        }))
        .unwrap();
        assert_eq!(status.members[0].name, "laptop");
        assert_eq!(status.blocked[0].name.as_deref(), Some("old-phone"));

        let invites: NetworkInviteListResult = serde_json::from_value(serde_json::json!({
            "invites": [{
                "id": "inv-1",
                "admin": true,
                "inbound": "everyone",
                "outbound": "everyone",
                "expires_at_policy": 1700000100,
                "invite_expires_at": 1700000600,
                "joined": null
            }]
        }))
        .unwrap();
        assert_eq!(invites.invites.len(), 1);
        assert!(invites.invites[0].admin);
        assert_eq!(invites.invites[0].invite_expires_at, Some(1700000600));

        let rich_status: NetworkStatusResult = serde_json::from_value(serde_json::json!({
            "joined": true,
            "fingerprint": "abcd-1234",
            "equivocated": true,
            "rev": 9,
            "ticket_exp": 1700005000,
            "shadowed": [{"machine": "dev-ssh", "member": "dev-net"}]
        }))
        .unwrap();
        assert!(rich_status.equivocated);
        assert_eq!(rich_status.shadowed.len(), 1);
        assert_eq!(rich_status.rev, Some(9));

        let mac_session: LoginSession = serde_json::from_value(serde_json::json!({
            "id": 100027,
            "user": 501,
            "gui": null
        }))
        .unwrap();
        assert_eq!(mac_session.id, "100027");
        assert_eq!(mac_session.user, "501");
        assert_eq!(mac_session.gui, None);

        let str_session: LoginSession = serde_json::from_value(serde_json::json!({
            "id": "session-3",
            "user": "alice",
            "gui": true
        }))
        .unwrap();
        assert_eq!(str_session.id, "session-3");
        assert_eq!(str_session.user, "alice");
        assert_eq!(str_session.gui, Some(true));

        let keys: KeysResult = serde_json::from_value(serde_json::json!({
            "status": "working",
            "turn": 4
        }))
        .unwrap();
        assert_eq!(keys.status.as_deref(), Some("working"));
        assert_eq!(keys.turn, 4);

        let waited: WaitResult = serde_json::from_value(serde_json::json!({
            "terminal": "t1",
            "ended": true,
            "reason": "exit",
            "turn": 2,
            "status": "done",
            "children": []
        }))
        .unwrap();
        assert_eq!(waited.status.as_deref(), Some("done"));
    }
}
