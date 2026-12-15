//! One terminal's facts, as the core reports them.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::status::ProgramStatus;

/// A message a template could not send to the agent.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct FirstMessage {
    pub sent: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn: Option<u64>,
}

/// The program in the foreground of a terminal right now.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Foreground {
    pub pid: i32,
    pub name: String,
    #[serde(default)]
    pub argv: Vec<String>,
    #[serde(default)]
    pub cwd: String,
}

/// One terminal's facts: live or finished, here or on another machine.
///
/// This is the wire shape of `terminal.get` and of each entry that
/// `terminal.list` and `events.subscribe` return. Only the facts that decide
/// what a terminal *is* are required: its address, and whether its program is
/// live or finished. Everything else defaults, so a core that leaves a fact out
/// still decodes, and fields this build does not know are ignored, so a newer
/// core can add facts without breaking it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Terminal {
    /// `t7` on this core, or `rohan/t7` on a machine this core has added.
    /// The address names the terminal for as long as the core's state lasts.
    pub address: String,
    /// Free-form `key=value` tags. The core never interprets them.
    #[serde(default)]
    pub labels: BTreeMap<String, String>,
    /// What was started, as given.
    #[serde(default)]
    pub argv: Vec<String>,
    /// Where it was started.
    #[serde(default)]
    pub cwd: String,
    /// `live` or `finished`.
    pub state: String,
    #[serde(default)]
    pub created_ms: u64,
    /// `exact`, or `inexact` after a core crash lost older history.
    #[serde(default)]
    pub screen: String,
    #[serde(default)]
    pub cols: u16,
    #[serde(default)]
    pub rows: u16,
    #[serde(default)]
    pub die_with_parent: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit_code: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finished_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first_message: Option<FirstMessage>,
    /// `None` once the program has finished.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub foreground: Option<Foreground>,
    /// Which terminal the program believes it runs in, fixed at start.
    #[serde(default)]
    pub identity: String,
    /// Whether a lost terminal is recovered in place.
    #[serde(default)]
    pub keep: bool,
    /// A name given at start or with `hc name`. Names are unique on a core.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default)]
    pub notify: bool,
    /// The terminal that started this one, when one did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paste_gap_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pid: Option<u32>,
    /// Why the program ended or is pending, in the core's own words:
    /// `exited`, `killed`, `server_stop`, `host_shutdown`, `signaled`,
    /// `holder_lost`, `stopped_by_restart` or `spawn_pending`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// Reports by id from a program that reports on several things.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub records: BTreeMap<String, ProgramStatus>,
    /// Whether the program ever sent a status report.
    #[serde(default)]
    pub reported: bool,
    /// Whether the terminal is removed right after it exits.
    #[serde(default)]
    pub rm: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signal: Option<i32>,
    /// The program's own word for what it is doing: absent when it never
    /// said, or after it exited.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<ProgramStatus>,
    /// When the status word last changed, in ms since the epoch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status_ms: Option<u64>,
    /// The key that interrupts the program, when it said one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stop: Option<String>,
    /// The key that submits a message, when it said one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub submit: Option<String>,
    /// The template that started it, when one did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub template: Option<String>,
    /// The terminal title the program set.
    #[serde(default)]
    pub title: String,
    /// Goes up each time the status leaves `working`.
    #[serde(default)]
    pub turn: u64,
}

/// Every field of [`Terminal`] by its wire name. A notification that carries
/// only some of them is applied as a patch of these.
pub(crate) const TERMINAL_FIELDS: &[&str] = &[
    "address",
    "labels",
    "argv",
    "cwd",
    "state",
    "created_ms",
    "screen",
    "cols",
    "rows",
    "die_with_parent",
    "exit_code",
    "finished_ms",
    "first_message",
    "foreground",
    "identity",
    "keep",
    "name",
    "notify",
    "parent",
    "paste_gap_ms",
    "pid",
    "reason",
    "records",
    "reported",
    "rm",
    "signal",
    "status",
    "status_ms",
    "stop",
    "submit",
    "template",
    "title",
    "turn",
];

impl Terminal {
    /// A minimal live terminal, handy for tests and for placeholders before
    /// the first facts arrive.
    #[must_use]
    pub fn live(address: impl Into<String>) -> Self {
        Self {
            address: address.into(),
            labels: BTreeMap::new(),
            argv: Vec::new(),
            cwd: String::new(),
            state: "live".into(),
            created_ms: 0,
            screen: String::new(),
            cols: 0,
            rows: 0,
            die_with_parent: false,
            exit_code: None,
            finished_ms: None,
            first_message: None,
            foreground: None,
            identity: String::new(),
            keep: false,
            name: None,
            notify: false,
            parent: None,
            paste_gap_ms: None,
            pid: None,
            reason: None,
            records: BTreeMap::new(),
            reported: false,
            rm: false,
            signal: None,
            status: None,
            status_ms: None,
            stop: None,
            submit: None,
            template: None,
            title: String::new(),
            turn: 0,
        }
    }

    /// Whether its program still runs. Anything but `finished` counts as
    /// live, so an unknown state word keeps a terminal usable.
    #[must_use]
    pub fn is_live(&self) -> bool {
        self.state != "finished"
    }

    #[must_use]
    pub fn is_finished(&self) -> bool {
        self.state == "finished"
    }

    /// The status word the program reported, if it ever did.
    #[must_use]
    pub fn program_state(&self) -> Option<crate::status::ProgramState> {
        self.status.as_ref().map(ProgramStatus::state)
    }

    /// Whether its program reported that it is blocked and waiting.
    #[must_use]
    pub fn needs_attention(&self) -> bool {
        self.status
            .as_ref()
            .is_some_and(ProgramStatus::needs_attention)
    }

    /// Whether its program reported that it is working.
    #[must_use]
    pub fn is_working(&self) -> bool {
        self.status.as_ref().is_some_and(ProgramStatus::is_working)
    }

    /// Whether this terminal runs an agent: a program that reports its own
    /// status, or one started from a template. A finished agent still counts;
    /// its last screen and history can be read.
    #[must_use]
    pub fn is_agent(&self) -> bool {
        self.reported || self.status.is_some() || self.template.is_some()
    }

    /// The agent's display name, when the terminal runs one. The first of
    /// these that is set wins:
    ///
    /// 1. an `agent` label,
    /// 2. the template that started it,
    /// 3. the name the program reports for itself,
    /// 4. the name of the program that was started.
    #[must_use]
    pub fn agent_name(&self) -> Option<String> {
        if !self.is_agent() {
            return None;
        }
        let label = self
            .labels
            .get("agent")
            .map(String::as_str)
            .unwrap_or("")
            .trim();
        let template = self.template.as_deref().unwrap_or("").trim();
        let app = self
            .status
            .as_ref()
            .map(|s| s.app.as_str())
            .unwrap_or("")
            .trim();
        let program = self.argv.first().map(|a| file_name(a)).unwrap_or("").trim();
        Some(
            [label, template, app, program]
                .into_iter()
                .find(|part| !part.is_empty())
                .unwrap_or("Agent")
                .to_owned(),
        )
    }

    /// The name to show for the terminal: its own name if it has one, else
    /// the title its program set, else its address.
    #[must_use]
    pub fn display_title(&self) -> &str {
        [self.name.as_deref().unwrap_or(""), self.title.as_str()]
            .into_iter()
            .map(str::trim)
            .find(|part| !part.is_empty())
            .unwrap_or(self.address.as_str())
    }

    /// The machine the terminal runs on: `None` on this core, else the name
    /// the core uses for it.
    #[must_use]
    pub fn machine(&self) -> Option<&str> {
        split_address(&self.address).0
    }

    /// The part of the address that names the terminal on its own core:
    /// `t7` for `rohan/t7`.
    #[must_use]
    pub fn local_address(&self) -> &str {
        split_address(&self.address).1
    }
}

fn file_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

/// Splits a terminal address into its machine and its local part.
/// `t7` is `(None, "t7")`; `rohan/t7` is `(Some("rohan"), "t7")`.
#[must_use]
pub fn split_address(address: &str) -> (Option<&str>, &str) {
    match address.split_once('/') {
        Some((machine, local)) => (Some(machine), local),
        None => (None, address),
    }
}

/// Joins a machine name and a local address.
#[must_use]
pub fn qualified_address(machine: Option<&str>, local: &str) -> String {
    match machine {
        Some(machine) if !machine.is_empty() => format!("{machine}/{local}"),
        _ => local.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn agent_terminal(status: Option<&str>) -> Terminal {
        let mut terminal = Terminal::live("t1");
        terminal.reported = status.is_some();
        terminal.status = status.map(|state| ProgramStatus {
            state: state.into(),
            ..ProgramStatus::default()
        });
        terminal
    }

    #[test]
    fn required_fields_decode_and_the_rest_default() {
        let terminal: Terminal = serde_json::from_str(
            r#"{"address":"t7","labels":{},"argv":["claude"],"cwd":"/repo","state":"live","created_ms":5,"screen":"exact","cols":80,"rows":24}"#,
        )
        .unwrap();
        assert_eq!(terminal.address, "t7");
        assert_eq!(terminal.argv, vec!["claude"]);
        assert!(terminal.is_live());
        assert_eq!(terminal.status, None);
        assert_eq!(terminal.turn, 0);
        assert!(!terminal.reported);
        assert!(
            !terminal.is_agent(),
            "a program that never reported is not an agent"
        );
    }

    #[test]
    fn unknown_fields_and_future_state_words_are_tolerated() {
        let terminal: Terminal = serde_json::from_str(
            r#"{"address":"t7","labels":{},"argv":[],"cwd":"","state":"paused","created_ms":0,"screen":"","cols":0,"rows":0,"future_fact":{"x":1}}"#,
        )
        .unwrap();
        assert_eq!(terminal.state, "paused");
        assert!(
            terminal.is_live(),
            "an unknown state keeps the terminal usable"
        );
    }

    #[test]
    fn a_missing_address_is_a_decode_error() {
        let error = serde_json::from_str::<Terminal>(r#"{"state":"live"}"#).unwrap_err();
        assert!(error.to_string().contains("address"), "{error}");
        // Whether the program is live decides what may be done with it.
        let error = serde_json::from_str::<Terminal>(r#"{"address":"t7"}"#).unwrap_err();
        assert!(error.to_string().contains("state"), "{error}");
        // Everything else defaults.
        let loose: Terminal = serde_json::from_str(r#"{"address":"t7","state":"live"}"#).unwrap();
        assert_eq!(loose.argv, Vec::<String>::new());
        assert_eq!(loose.cols, 0);
        assert_eq!(loose.created_ms, 0);
    }

    #[test]
    fn machine_addresses_split_on_the_slash() {
        assert_eq!(split_address("t7"), (None, "t7"));
        assert_eq!(split_address("rohan/t7"), (Some("rohan"), "t7"));
        assert_eq!(split_address("rohan/"), (Some("rohan"), ""));
        assert_eq!(qualified_address(None, "t7"), "t7");
        assert_eq!(qualified_address(Some("rohan"), "t7"), "rohan/t7");
        assert_eq!(qualified_address(Some(""), "t7"), "t7");

        let remote = Terminal::live("rohan/t7");
        assert_eq!(remote.machine(), Some("rohan"));
        assert_eq!(remote.local_address(), "t7");
        let local = Terminal::live("t7");
        assert_eq!(local.machine(), None);
        assert_eq!(local.local_address(), "t7");
    }

    #[test]
    fn a_finished_terminal_is_not_live() {
        let mut terminal = Terminal::live("t1");
        terminal.state = "finished".into();
        terminal.exit_code = Some(0);
        assert!(terminal.is_finished());
        assert!(!terminal.is_live());
    }

    #[test]
    fn agent_detection_follows_reports_and_templates() {
        assert!(!Terminal::live("t1").is_agent());
        assert!(
            agent_terminal(Some("working")).is_agent(),
            "a status report makes an agent"
        );
        let mut finished = agent_terminal(Some("done"));
        finished.state = "finished".into();
        finished.status = None;
        assert!(finished.is_agent(), "a finished agent still counts");

        let mut templated = Terminal::live("t2");
        templated.template = Some("claude".into());
        assert!(templated.is_agent());

        let mut custom = Terminal::live("t3");
        custom.labels.insert("agent".into(), "reviewer".into());
        assert!(!custom.is_agent(), "a label alone does not make an agent");
    }

    #[test]
    fn agent_names_come_from_the_first_source_that_is_set() {
        let mut terminal = agent_terminal(Some("working"));
        assert_eq!(
            terminal.agent_name(),
            Some("Agent".into()),
            "nothing to name it by"
        );

        terminal.argv = vec!["/usr/local/bin/claude".into()];
        assert_eq!(
            terminal.agent_name().as_deref(),
            Some("claude"),
            "only the program name is kept from the path"
        );
        terminal.argv = vec![r"C:\tools\codex.exe".into()];
        assert_eq!(
            terminal.agent_name().as_deref(),
            Some("codex.exe"),
            "and from a Windows path"
        );

        terminal.status.as_mut().unwrap().app = "Claude Code".into();
        assert_eq!(
            terminal.agent_name().as_deref(),
            Some("Claude Code"),
            "the program's own name outranks the executable"
        );

        terminal.template = Some("codex".into());
        assert_eq!(
            terminal.agent_name().as_deref(),
            Some("codex"),
            "the template outranks the report"
        );

        terminal.labels.insert("agent".into(), "Reviewer".into());
        assert_eq!(
            terminal.agent_name().as_deref(),
            Some("Reviewer"),
            "a label outranks everything"
        );

        terminal.labels.insert("agent".into(), "  ".into());
        assert_eq!(
            terminal.agent_name().as_deref(),
            Some("codex"),
            "a blank label is skipped"
        );

        assert_eq!(Terminal::live("t9").agent_name(), None, "not an agent");
    }

    #[test]
    fn display_title_prefers_the_name_then_the_title_then_the_address() {
        let mut terminal = Terminal::live("t7");
        assert_eq!(terminal.display_title(), "t7");
        terminal.title = "  vim: ~/.zshrc  ".into();
        assert_eq!(
            terminal.display_title(),
            "vim: ~/.zshrc",
            "trimmed for display"
        );
        terminal.name = Some("build".into());
        assert_eq!(terminal.display_title(), "build");
        terminal.name = Some("   ".into());
        assert_eq!(
            terminal.display_title(),
            "vim: ~/.zshrc",
            "a blank name is skipped"
        );
    }

    #[test]
    fn program_state_mirrors_the_status_report() {
        assert_eq!(Terminal::live("t1").program_state(), None);
        assert_eq!(
            agent_terminal(Some("Blocked")).program_state(),
            Some(crate::status::ProgramState::Blocked)
        );
    }

    #[test]
    fn every_wire_field_name_is_a_field_the_decoder_reads() {
        // A patch is applied by wire name, and an unknown name would be
        // ignored without a word. So each name is proven to be read by giving
        // it a nested array, which no field accepts.
        for field in TERMINAL_FIELDS {
            let mut value = serde_json::json!({"address": "t7", "state": "live"});
            value[*field] = serde_json::json!([[]]);
            assert!(
                serde_json::from_value::<Terminal>(value.clone()).is_err(),
                "`{field}` is not read as a wire field"
            );
        }
        // And the list is complete: it holds every field the decoder writes.
        let mut full = Terminal::live("t7");
        full.exit_code = Some(0);
        full.finished_ms = Some(1);
        full.first_message = Some(FirstMessage::default());
        full.foreground = Some(Foreground::default());
        full.name = Some("worker".into());
        full.parent = Some("t3".into());
        full.paste_gap_ms = Some(2);
        full.pid = Some(4);
        full.reason = Some("exited".into());
        full.signal = Some(0);
        full.status = Some(ProgramStatus::default());
        full.status_ms = Some(3);
        full.stop = Some("esc".into());
        full.submit = Some("enter".into());
        full.template = Some("claude".into());
        full.records
            .insert("child".into(), ProgramStatus::default());
        full.labels.insert("team".into(), "infra".into());
        let written = serde_json::to_value(&full).unwrap();
        let keys: Vec<&str> = written
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        assert_eq!(keys.len(), TERMINAL_FIELDS.len(), "{keys:?}");
        for key in keys {
            assert!(
                TERMINAL_FIELDS.contains(&key),
                "`{key}` is written but missing from TERMINAL_FIELDS"
            );
        }
        assert_eq!(serde_json::from_value::<Terminal>(written).unwrap(), full);
    }
    #[test]
    fn optional_facts_round_trip() {
        let terminal: Terminal = serde_json::from_value(serde_json::json!({
            "address": "rohan/t7", "labels": {"role": "worker"}, "argv": ["node"], "cwd": "/w",
            "state": "finished", "created_ms": 1, "screen": "exact", "cols": 80, "rows": 24,
            "exit_code": 3, "finished_ms": 9, "reason": "exited", "signal": null,
            "foreground": {"pid": 4, "name": "node", "argv": ["node"], "cwd": "/w"},
            "status": {"state": "blocked", "kind": "permission", "progress": 10, "msg": "allow?", "app": "claude", "title": "task"},
            "template": "claude", "turn": 2, "name": "worker-1", "parent": "t3"
        }))
        .unwrap();
        assert_eq!(terminal.exit_code, Some(3));
        assert_eq!(terminal.reason.as_deref(), Some("exited"));
        assert_eq!(terminal.foreground.as_ref().map(|f| f.pid), Some(4));
        assert_eq!(
            terminal.status.as_ref().unwrap().kind.as_deref(),
            Some("permission")
        );
        assert_eq!(terminal.name.as_deref(), Some("worker-1"));
        assert_eq!(terminal.parent.as_deref(), Some("t3"));
    }
}
