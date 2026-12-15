//! Pure in-app and OS toast queue + snapshot status-transition detector.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use crate::snapshot::TerminalSnapshot;
use crate::status::ProgramState;

/// Where toast notifications are delivered, mirroring [`herdr_prefs::Toast::delivery`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ToastDelivery {
    Off,
    #[default]
    Herdr,
    System,
}

impl ToastDelivery {
    #[must_use]
    pub fn from_setting(value: &str) -> Self {
        match value.trim().to_ascii_lowercase().as_str() {
            "off" => Self::Off,
            "system" => Self::System,
            _ => Self::Herdr,
        }
    }
}

impl From<&herdr_prefs::Toast> for ToastDelivery {
    fn from(toast: &herdr_prefs::Toast) -> Self {
        Self::from_setting(&toast.delivery)
    }
}

const TOAST_QUEUE_LIMIT: usize = 8;
const TOAST_GRACE: Duration = Duration::from_secs(1);
const TOAST_RECHECK: Duration = Duration::from_millis(50);

/// Categories of notification delivered by the toast queue.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NoticeKind {
    NeedsAttention,
    Finished,
    OutputMatched,
    UpdateInstalled,
    Other(String),
}

impl NoticeKind {
    fn duration(&self) -> Duration {
        match self {
            Self::NeedsAttention => Duration::from_secs(8),
            Self::UpdateInstalled => Duration::from_secs(3),
            Self::Finished | Self::OutputMatched | Self::Other(_) => Duration::from_secs(5),
        }
    }

    fn is_agent(&self) -> bool {
        matches!(self, Self::NeedsAttention | Self::Finished)
    }
}

/// One pending notification awaiting delivery checks or display.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    pub kind: NoticeKind,
    pub title: String,
    pub body: String,
    pub space_id: String,
    pub pane_id: String,
    pub received: Instant,
}

/// The currently visible in-app toast and remaining lifetime.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActiveToast {
    pub notice: Notice,
    pub remaining: Duration,
}

/// Window state against which the queue validates notice delivery on each tick.
pub struct ToastContext<'a> {
    pub snapshot: Option<&'a TerminalSnapshot>,
    pub active_space_id: &'a str,
    pub visible_panes: &'a [String],
    pub window_active: bool,
    pub delivery: ToastDelivery,
    pub delay: Duration,
}

/// Output of advancing [`ToastQueue::tick`].
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ToastTick {
    pub in_app: Option<ActiveToast>,
    pub system: Vec<Notice>,
    pub next_wake: Option<Duration>,
}

/// Delivers notifications sequentially in-app or immediately to the OS when ready.
#[derive(Debug, Default)]
pub struct ToastQueue {
    pending: Vec<Notice>,
    visible: Option<Notice>,
    remaining: Duration,
    counted_at: Option<Instant>,
}

impl ToastQueue {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Enqueues a notice, replacing any earlier queued or visible notice for the same pane.
    pub fn receive(&mut self, notice: Notice) {
        if !notice.pane_id.is_empty() {
            self.pending.retain(|old| old.pane_id != notice.pane_id);
            if self
                .visible
                .as_ref()
                .is_some_and(|v| v.pane_id == notice.pane_id)
            {
                self.visible = None;
            }
        }
        if self.pending.len() >= TOAST_QUEUE_LIMIT {
            self.pending.remove(0);
        }
        self.pending.push(notice);
    }

    /// Advances toast timers and drains ready system notifications.
    pub fn tick(&mut self, now: Instant, ctx: &ToastContext<'_>) -> ToastTick {
        if ctx.delivery == ToastDelivery::Off {
            self.pending.clear();
            self.visible = None;
            return ToastTick::default();
        }
        if ctx.delivery != ToastDelivery::Herdr {
            self.visible = None;
        }
        if let Some(vis) = &self.visible {
            if self.on_screen(vis, ctx) {
                self.visible = None;
            } else {
                if let Some(prev) = self.counted_at
                    && now > prev
                {
                    self.remaining = self.remaining.saturating_sub(now.duration_since(prev));
                }
                self.counted_at = if ctx.window_active { Some(now) } else { None };
                if self.remaining.is_zero() {
                    self.visible = None;
                }
            }
        }

        let mut system = Vec::new();
        let mut wake: Option<Duration> = None;
        let old_pending = std::mem::take(&mut self.pending);
        for notice in old_pending {
            match self.check(&notice, now, ctx) {
                Check::Drop => {}
                Check::Wait(retry) => {
                    self.pending.push(notice);
                    wake = soonest(wake, Some(retry));
                }
                Check::Ready => {
                    if ctx.delivery == ToastDelivery::System {
                        system.push(notice);
                    } else if self.visible.is_none() {
                        self.remaining = notice.kind.duration();
                        self.counted_at = if ctx.window_active { Some(now) } else { None };
                        self.visible = Some(notice);
                    } else {
                        self.pending.push(notice);
                    }
                }
            }
        }

        let in_app = self.visible.as_ref().map(|notice| {
            if ctx.window_active {
                wake = soonest(wake, Some(self.remaining));
            }
            ActiveToast {
                notice: notice.clone(),
                remaining: self.remaining,
            }
        });
        ToastTick {
            in_app,
            system,
            next_wake: wake,
        }
    }

    pub fn dismiss(&mut self) {
        self.visible = None;
    }

    pub fn open(&mut self) -> Option<Notice> {
        self.visible.take()
    }

    fn check(&self, notice: &Notice, now: Instant, ctx: &ToastContext<'_>) -> Check {
        if notice.kind.is_agent()
            && let Some(wait) = (notice.received + ctx.delay).checked_duration_since(now)
            && !wait.is_zero()
        {
            return Check::Wait(wait);
        }
        if notice.kind.is_agent() && (!ctx.delay.is_zero() || notice.kind == NoticeKind::Finished) {
            if notice.pane_id.is_empty() {
                if notice.kind == NoticeKind::Finished {
                    return Check::Drop;
                }
            } else {
                let want = match notice.kind {
                    NoticeKind::NeedsAttention => "blocked",
                    NoticeKind::Finished => "done",
                    _ => "",
                };
                let status = ctx
                    .snapshot
                    .and_then(|snap| snap.terminal(&notice.pane_id))
                    .and_then(|t| t.status.as_ref())
                    .map(|s| s.state.to_ascii_lowercase())
                    .unwrap_or_default();
                if status != want {
                    if status.is_empty()
                        || (notice.kind == NoticeKind::Finished && status == "working")
                    {
                        return if now.saturating_duration_since(notice.received) < TOAST_GRACE {
                            Check::Wait(TOAST_RECHECK)
                        } else {
                            Check::Drop
                        };
                    }
                    return Check::Drop;
                }
            }
        }
        if self.on_screen(notice, ctx) {
            return Check::Drop;
        }
        Check::Ready
    }

    fn on_screen(&self, notice: &Notice, ctx: &ToastContext<'_>) -> bool {
        if notice.kind == NoticeKind::OutputMatched {
            return false;
        }
        if ctx.delivery == ToastDelivery::System && !ctx.window_active {
            return false;
        }
        if !notice.pane_id.is_empty() && ctx.visible_panes.iter().any(|p| p == &notice.pane_id) {
            return true;
        }
        !notice.space_id.is_empty() && notice.space_id == ctx.active_space_id
    }
}

enum Check {
    Ready,
    Wait(Duration),
    Drop,
}

fn soonest(a: Option<Duration>, b: Option<Duration>) -> Option<Duration> {
    match (a, b) {
        (None, x) | (x, None) => x,
        (Some(x), Some(y)) => Some(x.min(y)),
    }
}

/// Detects meaningful agent status transitions across snapshots to emit [`Notice`]s.
#[derive(Debug, Default)]
pub struct StatusTransitionTracker {
    previous: BTreeMap<String, ProgramState>,
}

impl StatusTransitionTracker {
    pub fn observe(
        &mut self,
        snapshot: &TerminalSnapshot,
        pane_spaces: &BTreeMap<String, String>,
        now: Instant,
    ) -> Vec<Notice> {
        let mut notices = Vec::new();
        let mut next = BTreeMap::new();
        for term in snapshot.terminals() {
            let Some(state) = term.program_state() else {
                continue;
            };
            let prev = self.previous.get(&term.address);
            if prev != Some(&state) {
                let agent = term
                    .agent_name()
                    .unwrap_or_else(|| term.display_title().to_owned());
                let space_id = pane_spaces.get(&term.address).cloned().unwrap_or_default();
                let body = term
                    .status
                    .as_ref()
                    .map(|s| s.msg.clone())
                    .filter(|m| !m.is_empty())
                    .unwrap_or_else(|| term.display_title().to_owned());
                match &state {
                    ProgramState::Blocked => notices.push(Notice {
                        kind: NoticeKind::NeedsAttention,
                        title: format!("{agent} needs attention"),
                        body,
                        space_id,
                        pane_id: term.address.clone(),
                        received: now,
                    }),
                    ProgramState::Done if prev == Some(&ProgramState::Working) => {
                        notices.push(Notice {
                            kind: NoticeKind::Finished,
                            title: format!("{agent} finished"),
                            body,
                            space_id,
                            pane_id: term.address.clone(),
                            received: now,
                        })
                    }
                    _ => {}
                }
            }
            next.insert(term.address.clone(), state);
        }
        self.previous = next;
        notices
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::snapshot::snapshot_from_terminals;
    use crate::status::ProgramStatus;
    use crate::terminal::Terminal;

    #[test]
    fn visible_space_suppresses_in_app_toast_and_background_window_allows_system_toast() {
        let t0 = Instant::now();
        let mut q = ToastQueue::new();
        let mut term = Terminal::live("t1");
        term.status = Some(ProgramStatus {
            state: "blocked".into(),
            ..Default::default()
        });
        let snap = snapshot_from_terminals(vec![term]).unwrap();

        q.receive(Notice {
            kind: NoticeKind::NeedsAttention,
            title: "Agent needs input".into(),
            body: String::new(),
            space_id: "s1".into(),
            pane_id: "t1".into(),
            received: t0,
        });

        let hidden = q.tick(
            t0,
            &ToastContext {
                snapshot: Some(&snap),
                active_space_id: "s1",
                visible_panes: &[],
                window_active: true,
                delivery: ToastDelivery::Herdr,
                delay: Duration::ZERO,
            },
        );
        assert!(hidden.in_app.is_none());

        q.receive(Notice {
            kind: NoticeKind::NeedsAttention,
            title: "Agent needs input".into(),
            body: String::new(),
            space_id: "s1".into(),
            pane_id: "t1".into(),
            received: t0,
        });
        let sys = q.tick(
            t0,
            &ToastContext {
                snapshot: Some(&snap),
                active_space_id: "s1",
                visible_panes: &["t1".into()],
                window_active: false,
                delivery: ToastDelivery::System,
                delay: Duration::ZERO,
            },
        );
        assert_eq!(sys.system.len(), 1);
    }

    #[test]
    fn tracker_emits_on_blocked_and_working_to_done() {
        let t0 = Instant::now();
        let mut tracker = StatusTransitionTracker::default();
        let mut t = Terminal::live("t1");
        t.status = Some(ProgramStatus {
            state: "working".into(),
            app: "claude".into(),
            ..Default::default()
        });
        let s1 = snapshot_from_terminals(vec![t.clone()]).unwrap();
        assert!(tracker.observe(&s1, &BTreeMap::new(), t0).is_empty());

        t.status.as_mut().unwrap().state = "done".into();
        let s2 = snapshot_from_terminals(vec![t]).unwrap();
        let notices = tracker.observe(&s2, &BTreeMap::new(), t0);
        assert_eq!(notices.len(), 1);
        assert_eq!(notices[0].kind, NoticeKind::Finished);
    }
}
