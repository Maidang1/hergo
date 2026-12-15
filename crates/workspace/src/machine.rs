//! The machines a core has added, and the core itself.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use thiserror::Error;

/// The core this window is connected to.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct CoreInfo {
    /// A permanent random id, reset only when the core's state is wiped.
    pub id: String,
    /// A display name, the hostname by default.
    pub name: String,
}

/// The line to a machine, as the core reports it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum MachineState {
    Connecting,
    Connected,
    NeedsLogin,
    NeedsUpdate,
    Unreachable,
    Blocked,
    InboundOnly,
    Other(String),
}

impl MachineState {
    /// Classifies the core's word for the state of a line.
    #[must_use]
    pub fn parse(word: &str) -> Self {
        match word {
            "connecting" => Self::Connecting,
            "connected" => Self::Connected,
            "needs_login" => Self::NeedsLogin,
            "needs_update" => Self::NeedsUpdate,
            "unreachable" => Self::Unreachable,
            "blocked" => Self::Blocked,
            "inbound_only" => Self::InboundOnly,
            other => Self::Other(other.to_owned()),
        }
    }

    /// The word the core uses.
    #[must_use]
    pub fn as_str(&self) -> &str {
        match self {
            Self::Connecting => "connecting",
            Self::Connected => "connected",
            Self::NeedsLogin => "needs_login",
            Self::NeedsUpdate => "needs_update",
            Self::Unreachable => "unreachable",
            Self::Blocked => "blocked",
            Self::InboundOnly => "inbound_only",
            Self::Other(word) => word,
        }
    }

    /// Whether terminals on this machine can be reached now. An unknown word
    /// is not trusted: the core said something this build does not understand.
    #[must_use]
    pub const fn is_connected(&self) -> bool {
        matches!(self, Self::Connected)
    }
}

/// One machine as `machine.list` reports it: its profile and its line now.
///
/// The core itself is not in the list. A space or terminal with no machine
/// belongs to this core.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MachineInfo {
    /// What this core calls it: `rohan` in `rohan/t7`.
    pub name: String,
    /// How it is reached: an ssh target, or, with `via`, a command.
    pub target: String,
    /// The other core's permanent id.
    pub id: String,
    /// What that core calls itself, its hostname.
    pub host: String,
    /// Its core version when last seen.
    pub version: String,
    pub state: String,
    /// Short-lived, a sandbox for one task. Pickers show it apart from the
    /// machines that stay.
    #[serde(default)]
    pub temporary: bool,
    /// `target` is a command that runs a shell line there.
    #[serde(default)]
    pub via: bool,
    /// This machine is a member of the user's network.
    #[serde(default)]
    pub network: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub admin: Option<bool>,
    /// When a temporary network device's access ends, in Unix seconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inbound: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outbound: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keeps_running_after_logout: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub logout_linger_user: Option<String>,
    /// The core session there; absent for its default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    /// When a local ssh entry hides a network member with the same core id,
    /// that member's name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shadows_network: Option<String>,
    /// Since when it has not been connected, in ms since the epoch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub since_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
}

impl MachineInfo {
    /// A machine for tests and fixtures.
    #[must_use]
    pub fn new(name: &str, state: &str) -> Self {
        Self {
            name: name.into(),
            target: name.into(),
            id: name.into(),
            host: name.into(),
            version: String::new(),
            state: state.into(),
            temporary: false,
            via: false,
            network: false,
            admin: None,
            expires_at: None,
            inbound: None,
            outbound: None,
            keeps_running_after_logout: None,
            key: None,
            logout_linger_user: None,
            session: None,
            shadows_network: None,
            since_ms: None,
            why: None,
        }
    }

    /// The line's state, classified.
    #[must_use]
    pub fn state(&self) -> MachineState {
        MachineState::parse(&self.state)
    }

    /// Whether the line is up and terminals there can be used now.
    #[must_use]
    pub fn is_connected(&self) -> bool {
        self.state().is_connected()
    }
}

/// Why a machine list could not be read.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum MachineError {
    #[error("the machine list is not an object")]
    NotAnObject,
    #[error("the machine list has no `machines` array")]
    MissingMachines,
    #[error("machine entry {0} is malformed: {1}")]
    Malformed(usize, String),
}

/// Reads the result of `machine.list`.
pub fn parse_machine_list(result: &Value) -> Result<Vec<MachineInfo>, MachineError> {
    let object = result.as_object().ok_or(MachineError::NotAnObject)?;
    let machines = object
        .get("machines")
        .ok_or(MachineError::MissingMachines)?;
    let machines = machines.as_array().ok_or(MachineError::MissingMachines)?;
    machines
        .iter()
        .enumerate()
        .map(|(index, value)| {
            serde_json::from_value(value.clone())
                .map_err(|error| MachineError::Malformed(index, error.to_string()))
        })
        .collect()
}

/// Reads the `machines` array of a `terminal.list` result. A core that sends
/// none is read as having added none.
pub fn parse_embedded_machines(result: &Value) -> Result<Vec<MachineInfo>, MachineError> {
    match result.as_object().and_then(|o| o.get("machines")) {
        Some(machines) if !machines.is_null() => {
            let machines = machines.as_array().ok_or(MachineError::MissingMachines)?;
            machines
                .iter()
                .enumerate()
                .map(|(index, value)| {
                    serde_json::from_value(value.clone())
                        .map_err(|error| MachineError::Malformed(index, error.to_string()))
                })
                .collect()
        }
        _ => Ok(Vec::new()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn machine_states_round_trip_and_only_connected_is_connected() {
        for word in [
            "connecting",
            "connected",
            "needs_login",
            "needs_update",
            "unreachable",
            "blocked",
            "inbound_only",
        ] {
            let state = MachineState::parse(word);
            assert_eq!(state.as_str(), word);
            assert_eq!(state.is_connected(), word == "connected", "{word}");
        }
        let unknown = MachineState::parse("paused");
        assert_eq!(unknown.as_str(), "paused");
        assert!(
            !unknown.is_connected(),
            "an unknown word is not trusted as a live line"
        );
    }

    #[test]
    fn machine_list_decodes() {
        let result = serde_json::json!({"machines": [
            {"name": "rohan", "target": "vps", "id": "core-1", "host": "vps.example", "version": "0.1.23",
             "state": "connected", "temporary": true, "since_ms": null},
            {"name": "laptop", "target": "me@laptop", "id": "core-2", "host": "laptop", "version": "0.1.20", "state": "unreachable", "since_ms": 1700000000000u64, "why": "ssh timed out"}
        ]});
        let machines = parse_machine_list(&result).unwrap();
        assert_eq!(machines.len(), 2);
        assert_eq!(machines[0].name, "rohan");
        assert!(machines[0].temporary);
        assert!(machines[0].is_connected());
        assert_eq!(machines[0].since_ms, None, "a present null clears a value");
        assert_eq!(machines[1].state(), MachineState::Unreachable);
        assert_eq!(machines[1].since_ms, Some(1700000000000));
        assert!(!machines[1].is_connected());
    }

    #[test]
    fn machine_list_errors_name_the_entry() {
        assert_eq!(
            parse_machine_list(&serde_json::json!("x")).unwrap_err(),
            MachineError::NotAnObject
        );
        assert_eq!(
            parse_machine_list(&serde_json::json!({})).unwrap_err(),
            MachineError::MissingMachines
        );
        assert_eq!(
            parse_machine_list(&serde_json::json!({"machines": 3})).unwrap_err(),
            MachineError::MissingMachines
        );
        let error = parse_machine_list(
            &serde_json::json!({"machines": [{"name": "x", "state": "connected"}]}),
        )
        .unwrap_err();
        assert!(matches!(error, MachineError::Malformed(0, _)), "{error}");
    }

    #[test]
    fn embedded_machine_list_is_optional() {
        assert_eq!(
            parse_embedded_machines(&serde_json::json!({"terminals": []})).unwrap(),
            Vec::<MachineInfo>::new()
        );
        assert_eq!(
            parse_embedded_machines(&serde_json::json!({"machines": null})).unwrap(),
            Vec::<MachineInfo>::new()
        );
        let machines = parse_embedded_machines(&serde_json::json!({"machines": [
            {"name": "rohan", "target": "vps", "id": "c", "host": "h", "version": "1", "state": "connected"}
        ]})).unwrap();
        assert_eq!(machines[0].name, "rohan");
    }

    #[test]
    fn core_info_decodes_from_hello() {
        let core: CoreInfo =
            serde_json::from_value(serde_json::json!({"id": "abc", "name": "my-host"})).unwrap();
        assert_eq!(core.id, "abc");
        assert_eq!(core.name, "my-host");
    }
}
