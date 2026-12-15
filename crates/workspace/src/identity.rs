//! Identity stamps and guards for work that completes asynchronously.
//!
//! Four numbers decide whether a late message still describes what the user is
//! looking at. Each has its own lifetime, and conflating them is how a reply
//! about a terminal that was already closed ends up acting on a different one.
//!
//! | Value | Lifetime | Guards |
//! |---|---|---|
//! | [`TargetId`] | The logical core this window is bound to. A new one is allocated only when the user explicitly switches cores; a plain reconnect keeps it, even when the socket string is the same. | everything |
//! | [`Epoch`] | One state-connection lifetime. Increments on every (re)connect. | state and RPC messages only |
//! | [`ViewRevision`] | This window's selection. Increments on every user-driven selection change. | results that would move the selection |
//! | [`Generation`] | One attach stream for one terminal. Attaching the same address again allocates a new one. | terminal stream callbacks |
//!
//! An epoch alone is not enough to trust a result: the user may have switched
//! spaces on the same connection while it was in flight. That is what
//! [`ViewRevision`] is for. A terminal stream, on the other hand, must survive
//! JSON reconnects, so it is checked against [`TargetId`] and [`Generation`]
//! and deliberately ignores the epoch.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};
use thiserror::Error;

macro_rules! counter {
    ($(#[$doc:meta])* $name:ident) => {
        $(#[$doc])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default, Serialize, Deserialize)]
        pub struct $name(pub u64);

        impl $name {
            /// The first value handed out.
            pub const FIRST: Self = Self(1);

            /// The value after this one.
            #[must_use]
            pub const fn next(self) -> Self {
                Self(self.0.wrapping_add(1))
            }
        }

        impl std::fmt::Display for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                write!(f, concat!(stringify!($name), "({})"), self.0)
            }
        }
    };
}

counter! {
    /// One state-connection lifetime. It increments on every (re)connect and
    /// constrains state and RPC messages only; it is never the identity of a
    /// terminal stream that outlives the connection.
    Epoch
}

counter! {
    /// This window's selection and view demand. It changes only when the user
    /// selects something, so a late result can tell that the user moved on.
    ViewRevision
}

counter! {
    /// One attach-stream lifetime for one terminal address. Attaching the same
    /// address again allocates a new generation, so a callback from the old
    /// stream cannot speak for the new one.
    Generation
}

counter! {
    /// How many snapshots this client has installed. It is a client-side count,
    /// not a sequence the core assigns.
    SnapshotRevision
}

counter! {
    /// One client action. It matches a result to the request that produced it;
    /// it does not claim the core deduplicates anything.
    OperationId
}

/// The logical core this window is bound to.
///
/// Two windows pointed at the same socket are still two targets: nothing
/// captured for one may be applied to the other.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default, Serialize, Deserialize,
)]
pub struct TargetId(pub u64);

static TARGETS: AtomicU64 = AtomicU64::new(0);

impl TargetId {
    /// Allocates a target identity for a newly opened window or an explicit
    /// switch of cores. Reconnecting does not allocate.
    #[must_use]
    pub fn allocate() -> Self {
        Self(TARGETS.fetch_add(1, Ordering::Relaxed) + 1)
    }
}

impl std::fmt::Display for TargetId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "TargetId({})", self.0)
    }
}

/// Where the state connection to the core stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionState {
    Disconnected,
    Connecting,
    Subscribing,
    Bootstrapping,
    Ready,
    Resyncing,
    Reconnecting,
    Incompatible,
    Closed,
}

impl SessionState {
    /// Whether the published snapshot may be acted on. Only [`Self::Ready`]
    /// is: every other state shows data that may no longer hold.
    #[must_use]
    pub const fn is_ready(self) -> bool {
        matches!(self, Self::Ready)
    }
}

/// Why a message no longer describes the current view.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum Stale {
    #[error("the session target changed")]
    TargetChanged,
    #[error("the connection epoch changed")]
    EpochChanged,
    #[error("the view selection changed")]
    ViewChanged,
    #[error("the terminal attach was replaced or closed")]
    GenerationChanged,
    #[error("the session is not ready")]
    NotReady,
    #[error("terminal {0:?} is not known to the session")]
    UnknownTerminal(String),
    #[error("terminal {0:?} is no longer live")]
    TerminalGone(String),
}

/// Identity captured when a state-changing request is issued on behalf of the
/// current view.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Stamp {
    pub target: TargetId,
    pub epoch: Epoch,
    pub view: ViewRevision,
}

/// Identity of one terminal attach stream.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct AttachId {
    pub target: TargetId,
    /// The terminal's address, as the core spells it.
    pub address: String,
    pub generation: Generation,
}

/// Hands out the identities above and judges captured ones.
///
/// It is owned by one thread (the window's) and does no I/O.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct IdentityGuard {
    target: TargetId,
    epoch: Epoch,
    view: ViewRevision,
    generations: HashMap<String, Generation>,
}

impl IdentityGuard {
    #[must_use]
    pub fn new(target: TargetId) -> Self {
        Self {
            target,
            ..Self::default()
        }
    }

    #[must_use]
    pub const fn target(&self) -> TargetId {
        self.target
    }

    #[must_use]
    pub const fn epoch(&self) -> Epoch {
        self.epoch
    }

    #[must_use]
    pub const fn view(&self) -> ViewRevision {
        self.view
    }

    /// Captures the identity to stamp on a request issued now.
    #[must_use]
    pub const fn stamp(&self) -> Stamp {
        Stamp {
            target: self.target,
            epoch: self.epoch,
            view: self.view,
        }
    }

    /// Records a user-driven selection change and returns the new revision.
    /// Results stamped with any earlier revision no longer move the selection.
    pub fn bump_view(&mut self) -> ViewRevision {
        self.view = self.view.next();
        self.view
    }

    /// Starts a new connection lifetime. Terminal streams survive a
    /// reconnect, so their generations are left untouched.
    pub fn reconnect(&mut self) -> Epoch {
        self.epoch = self.epoch.next();
        self.epoch
    }

    /// Binds the window to another logical core. Everything captured before
    /// is stale: attached terminals belong to the old core. Returns `false`
    /// when the target is unchanged and nothing was reset.
    pub fn retarget(&mut self, target: TargetId) -> bool {
        if target == self.target {
            return false;
        }
        self.target = target;
        self.generations.clear();
        self.bump_view();
        true
    }

    /// The generation of a terminal's current attach stream, if any.
    #[must_use]
    pub fn generation(&self, address: &str) -> Option<Generation> {
        self.generations.get(address).copied()
    }

    /// Opens an attach stream for a terminal. Attaching an address that is
    /// already attached replaces its stream: the previous one is stale.
    pub fn attach(&mut self, address: impl Into<String>) -> AttachId {
        let address = address.into();
        let generation = self
            .generations
            .get(&address)
            .map_or(Generation::FIRST, |generation| generation.next());
        self.generations.insert(address.clone(), generation);
        AttachId {
            target: self.target,
            address,
            generation,
        }
    }

    /// Records that a terminal's attach stream ended.
    pub fn detach(&mut self, address: &str) {
        self.generations.remove(address);
    }

    /// Removes every attach stream, for example because a fresh snapshot
    /// showed that those terminals are gone.
    pub fn detach_all(&mut self) {
        self.generations.clear();
    }

    /// Whether a state or RPC message still belongs to this connection.
    /// The view revision is deliberately not compared: see [`Self::check_view`].
    pub fn check(&self, stamp: Stamp) -> Result<(), Stale> {
        if stamp.target != self.target {
            return Err(Stale::TargetChanged);
        }
        if stamp.epoch != self.epoch {
            return Err(Stale::EpochChanged);
        }
        Ok(())
    }

    /// [`Self::check`], plus the requirement that the user has not moved the
    /// selection since the request was issued. Use it for results that would
    /// otherwise move the selection.
    pub fn check_view(&self, stamp: Stamp) -> Result<(), Stale> {
        self.check(stamp)?;
        if stamp.view != self.view {
            return Err(Stale::ViewChanged);
        }
        Ok(())
    }

    /// Whether a terminal stream callback still speaks for the stream that is
    /// shown. The epoch is ignored on purpose: a JSON reconnect must not end a
    /// terminal that is still attached.
    pub fn check_attach(&self, id: &AttachId) -> Result<(), Stale> {
        if id.target != self.target {
            return Err(Stale::TargetChanged);
        }
        if self.generations.get(&id.address) != Some(&id.generation) {
            return Err(Stale::GenerationChanged);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn guard() -> IdentityGuard {
        let mut guard = IdentityGuard::new(TargetId(7));
        guard.reconnect();
        guard
    }

    #[test]
    fn counters_start_at_one_and_never_reuse_a_value() {
        assert_eq!(Epoch::default(), Epoch(0));
        assert_eq!(Epoch::FIRST, Epoch(1));
        assert_eq!(Epoch::FIRST.next(), Epoch(2));
        assert_eq!(ViewRevision::default().next(), ViewRevision(1));
        assert_eq!(Generation::FIRST.next().next(), Generation(3));
        assert_eq!(SnapshotRevision::default(), SnapshotRevision(0));
        assert_eq!(OperationId::FIRST, OperationId(1));
    }

    #[test]
    fn targets_are_allocated_once_and_never_reused() {
        let first = TargetId::allocate();
        let second = TargetId::allocate();
        assert_ne!(first, second, "a target identity is never handed out twice");
    }

    #[test]
    fn a_fresh_stamp_passes_every_guard() {
        let guard = IdentityGuard::new(TargetId(3));
        let stamp = guard.stamp();
        assert_eq!(guard.check(stamp), Ok(()));
        assert_eq!(guard.check_view(stamp), Ok(()));
        assert_eq!(guard.epoch(), Epoch(0));
        assert_eq!(guard.view(), ViewRevision(0));
    }

    #[test]
    fn a_reconnect_stales_rpc_traffic_but_keeps_the_view_and_attachments() {
        let mut guard = guard();
        let stamp = guard.stamp();
        let attach = guard.attach("t1");

        assert_eq!(guard.reconnect(), Epoch(2));
        assert_eq!(guard.check(stamp), Err(Stale::EpochChanged));
        assert_eq!(guard.check_view(stamp), Err(Stale::EpochChanged));
        assert_eq!(
            guard.check_attach(&attach),
            Ok(()),
            "a JSON reconnect must not end a terminal stream"
        );
        assert_eq!(
            guard.view(),
            ViewRevision(0),
            "reconnecting is not a selection change"
        );
    }

    #[test]
    fn a_selection_change_only_stales_results_that_move_the_selection() {
        let mut guard = guard();
        let before = guard.stamp();
        assert_eq!(guard.bump_view(), ViewRevision(1));

        assert_eq!(
            guard.check(before),
            Ok(()),
            "plain state traffic is unaffected"
        );
        assert_eq!(guard.check_view(before), Err(Stale::ViewChanged));
        assert_eq!(guard.check_view(guard.stamp()), Ok(()));
    }

    #[test]
    fn reattaching_a_terminal_stales_the_previous_stream() {
        let mut guard = guard();
        let first = guard.attach("t7");
        assert_eq!(first.generation, Generation::FIRST);
        assert_eq!(guard.generation("t7"), Some(Generation::FIRST));

        let second = guard.attach("t7");
        assert_eq!(second.generation, Generation(2));
        assert_eq!(guard.check_attach(&first), Err(Stale::GenerationChanged));
        assert_eq!(guard.check_attach(&second), Ok(()));

        guard.detach("t7");
        assert_eq!(guard.generation("t7"), None);
        assert_eq!(guard.check_attach(&second), Err(Stale::GenerationChanged));
        assert_eq!(
            guard.attach("t7").generation,
            Generation::FIRST,
            "a closed stream frees its address"
        );
    }

    #[test]
    fn switching_targets_stales_everything_from_the_old_core() {
        let mut guard = guard();
        let stamp = guard.stamp();
        let attach = guard.attach("t1");
        let view = guard.view();

        assert!(guard.retarget(TargetId(9)));
        assert_eq!(guard.target(), TargetId(9));
        assert_eq!(guard.check(stamp), Err(Stale::TargetChanged));
        assert_eq!(guard.check_attach(&attach), Err(Stale::TargetChanged));
        assert_eq!(guard.generation("t1"), None);
        assert_eq!(
            guard.view(),
            view.next(),
            "pending selection intents must not cross targets"
        );

        assert!(
            !guard.retarget(TargetId(9)),
            "binding the same target again is a no-op"
        );
        assert_eq!(guard.view(), view.next());
    }

    #[test]
    fn detach_all_ends_every_stream() {
        let mut guard = guard();
        let a = guard.attach("t1");
        let b = guard.attach("t2");
        guard.detach_all();
        assert_eq!(guard.check_attach(&a), Err(Stale::GenerationChanged));
        assert_eq!(guard.check_attach(&b), Err(Stale::GenerationChanged));
    }

    #[test]
    fn session_state_is_ready_only_when_ready() {
        for state in [
            SessionState::Disconnected,
            SessionState::Connecting,
            SessionState::Subscribing,
            SessionState::Bootstrapping,
            SessionState::Ready,
            SessionState::Resyncing,
            SessionState::Reconnecting,
            SessionState::Incompatible,
            SessionState::Closed,
        ] {
            assert_eq!(state.is_ready(), state == SessionState::Ready, "{state:?}");
        }
        assert_eq!(
            serde_json::to_string(&SessionState::Resyncing).unwrap(),
            "\"resyncing\""
        );
    }

    #[test]
    fn stamps_round_trip_through_json() {
        let mut guard = guard();
        guard.bump_view();
        let stamp = guard.stamp();
        let json = serde_json::to_value(stamp).unwrap();
        assert_eq!(
            json,
            serde_json::json!({"target": 7, "epoch": 1, "view": 1})
        );
        assert_eq!(serde_json::from_value::<Stamp>(json).unwrap(), stamp);
    }
}
