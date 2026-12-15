//! What the program inside a terminal says it is doing.
//!
//! Agent programs report through OSC 7501. The core keeps the report as the
//! program's own words (`herdr-core` translates nothing), so this module
//! classifies those words without ever rewriting them.

use serde::{Deserialize, Serialize};

/// One 7501 record: the program's own word for what it is doing, with the
/// details it chose to add.
///
/// Every field except `state` may be absent, and each means "the program did
/// not say".
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ProgramStatus {
    /// `idle`, `working`, `done`, `blocked` or `error`, or a word a newer
    /// program introduced. Never rewritten.
    pub state: String,
    /// `permission`, `question` or `auth`, when a blocked program said why.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    /// Completion, 0 to 100, while working or blocked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub progress: Option<u8>,
    /// What the program wants the user to know.
    #[serde(default)]
    pub msg: String,
    /// The program's name for itself.
    #[serde(default)]
    pub app: String,
    /// The program's name for its task.
    #[serde(default)]
    pub title: String,
}

/// The five states the core defines, with room for words it has not.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ProgramState {
    Idle,
    Working,
    Done,
    Blocked,
    Error,
    Other(String),
}

impl ProgramState {
    /// The states a core knows, in the order they are documented.
    pub const ALL: [ProgramState; 5] = [
        ProgramState::Idle,
        ProgramState::Working,
        ProgramState::Done,
        ProgramState::Blocked,
        ProgramState::Error,
    ];

    /// Classifies a status word. Matching ignores ASCII case, as the Go
    /// client did, but the word itself is kept for display.
    #[must_use]
    pub fn parse(word: &str) -> Self {
        if word.eq_ignore_ascii_case("idle") {
            Self::Idle
        } else if word.eq_ignore_ascii_case("working") {
            Self::Working
        } else if word.eq_ignore_ascii_case("done") {
            Self::Done
        } else if word.eq_ignore_ascii_case("blocked") {
            Self::Blocked
        } else if word.eq_ignore_ascii_case("error") {
            Self::Error
        } else {
            Self::Other(word.to_owned())
        }
    }

    /// The canonical spelling, or the program's own word for a state this
    /// build does not know.
    #[must_use]
    pub fn as_str(&self) -> &str {
        match self {
            Self::Idle => "idle",
            Self::Working => "working",
            Self::Done => "done",
            Self::Blocked => "blocked",
            Self::Error => "error",
            Self::Other(word) => word,
        }
    }

    /// The label the sidebar shows for this state.
    #[must_use]
    pub fn label(&self) -> &str {
        match self {
            Self::Working => "Working",
            Self::Idle => "Idle",
            Self::Blocked => "Waiting for reply",
            Self::Done => "Done",
            Self::Error => "Error",
            Self::Other(_) => "Unknown",
        }
    }

    /// Whether the agent stopped for the user.
    #[must_use]
    pub const fn needs_attention(&self) -> bool {
        matches!(self, Self::Blocked)
    }

    /// Whether the agent is in the middle of a turn.
    #[must_use]
    pub const fn is_working(&self) -> bool {
        matches!(self, Self::Working)
    }

    /// How urgently the state asks for attention, lower first. Blocked work
    /// outranks active work; a state this build does not know never masks a
    /// known one, so it ranks last.
    #[must_use]
    pub const fn rank(&self) -> usize {
        match self {
            Self::Blocked => 0,
            Self::Working => 1,
            Self::Done => 2,
            Self::Idle => 3,
            Self::Error | Self::Other(_) => 4,
        }
    }
}

impl ProgramStatus {
    /// The state as this build classifies it.
    #[must_use]
    pub fn state(&self) -> ProgramState {
        ProgramState::parse(&self.state)
    }

    /// Whether the program is blocked and waiting for the user.
    #[must_use]
    pub fn needs_attention(&self) -> bool {
        self.state().needs_attention()
    }

    /// Whether the program is working through a turn.
    #[must_use]
    pub fn is_working(&self) -> bool {
        self.state().is_working()
    }
}

/// The one state that represents a group of agents, or `None` when none of
/// them reported a state this build knows.
///
/// A space, a machine or the whole sidebar shows a single mark. The most
/// demanding state stands in for the group: one blocked agent must not hide
/// behind three that are merely working.
#[must_use]
pub fn representative_state<'a>(
    states: impl IntoIterator<Item = &'a ProgramState>,
) -> Option<ProgramState> {
    states
        .into_iter()
        .min_by_key(|state| state.rank())
        .filter(|state| state.rank() < 4)
        .cloned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_states_parse_case_insensitively_and_keep_their_spelling() {
        for state in ProgramState::ALL {
            assert_eq!(ProgramState::parse(state.as_str()), state);
            assert_eq!(
                ProgramState::parse(state.as_str().to_uppercase().as_str()),
                state
            );
        }
        assert_eq!(ProgramState::parse("Blocked"), ProgramState::Blocked);
        assert_eq!(ProgramState::parse("blocked").as_str(), "blocked");
    }

    #[test]
    fn unknown_states_are_kept_verbatim() {
        let state = ProgramState::parse("Thinking Hard");
        assert_eq!(state, ProgramState::Other("Thinking Hard".into()));
        assert_eq!(state.as_str(), "Thinking Hard");
        assert_eq!(state.label(), "Unknown");
        assert_ne!(
            state,
            ProgramState::parse("thinking hard"),
            "display words are not folded"
        );
        assert_eq!(ProgramState::parse(""), ProgramState::Other(String::new()));
    }

    #[test]
    fn ranking_puts_blocked_first_and_unknown_last() {
        let mut ranked: Vec<ProgramState> = ProgramState::ALL
            .iter()
            .cloned()
            .chain([ProgramState::Other("x".into())])
            .collect();
        ranked.sort_by_key(ProgramState::rank);
        assert_eq!(
            ranked,
            vec![
                ProgramState::Blocked,
                ProgramState::Working,
                ProgramState::Done,
                ProgramState::Idle,
                ProgramState::Error,
                ProgramState::Other("x".into())
            ]
        );
    }

    #[test]
    fn attention_predicates() {
        assert!(ProgramState::Blocked.needs_attention());
        assert!(!ProgramState::Working.needs_attention());
        assert!(ProgramState::Working.is_working());
        assert!(!ProgramState::Done.is_working());
    }

    #[test]
    fn representative_state_is_the_most_demanding_known_state() {
        let states = [
            ProgramState::Working,
            ProgramState::Done,
            ProgramState::Blocked,
        ];
        assert_eq!(representative_state(&states), Some(ProgramState::Blocked));
        assert_eq!(
            representative_state(&states[1..2]),
            Some(ProgramState::Done)
        );

        let unknown = ProgramState::Other("Future".into());
        assert_eq!(
            representative_state(std::slice::from_ref(&unknown)),
            None,
            "an unknown state shows no mark"
        );
        assert_eq!(
            representative_state(&[unknown, ProgramState::Working]),
            Some(ProgramState::Working),
            "unknown must not mask a known state"
        );
        assert_eq!(representative_state(std::iter::empty()), None);
    }

    #[test]
    fn status_decodes_with_only_a_state() {
        let status: ProgramStatus = serde_json::from_str(r#"{"state":"blocked"}"#).unwrap();
        assert_eq!(status.state(), ProgramState::Blocked);
        assert!(status.needs_attention());
        assert_eq!(status.kind, None);
        assert_eq!(status.progress, None);
        assert_eq!(status.msg, "");

        let full: ProgramStatus = serde_json::from_str(
            r#"{"state":"working","kind":null,"progress":42,"msg":"Running tests","app":"claude","title":"Fix bug"}"#,
        )
        .unwrap();
        assert_eq!(full.progress, Some(42));
        assert!(full.is_working());
        assert_eq!(full.app, "claude");
    }

    #[test]
    fn null_state_means_the_program_never_said() {
        #[derive(Deserialize)]
        struct Terminal {
            #[serde(default)]
            status: Option<ProgramStatus>,
        }
        let terminal: Terminal = serde_json::from_str(r#"{"status":null}"#).unwrap();
        assert_eq!(terminal.status, None);
        let terminal: Terminal = serde_json::from_str("{}").unwrap();
        assert_eq!(terminal.status, None);
    }

    #[test]
    fn unknown_fields_are_ignored_so_a_newer_core_still_decodes() {
        let status: ProgramStatus =
            serde_json::from_str(r#"{"state":"idle","future_field":true}"#).unwrap();
        assert_eq!(status.state(), ProgramState::Idle);
    }
}
