//! Root GPUI window controllers (`MainWindow` and `PlainWindow`) bridging
//! `CoreClient`, `WorkspaceDoc`, `TerminalSnapshot`, `TerminalView`,
//! `SidebarInfo` collector, `git-diff`, `prefs`, and `herdr-design` themes.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{
    App, Bounds, Context, Entity, FocusHandle, Focusable, KeyDownEvent, Pixels, Render, Size,
    Subscription, Task, Window, WindowAppearance, div, prelude::*, px,
};
use herdr_core_client::{
    AttachParams, CoreClient, CoreTarget, MachineView, RunParams, SubscriptionMessage,
    TemplateInfo, TerminalRecord, resolve_socket_path,
};
use herdr_design::{HerdrThemes, herdr_themes, shapes, window_colors};
use herdr_git_diff::{
    Changes, Commit, Diff, File as DiffFile, HighlightTheme, HighlightedDiff, Layout as DiffLayout,
    Request, Search, SearchCase, SearchOptions, SearchResults, build_diff, highlight,
    list as git_list, list_commit as git_list_commit, log as git_log, read as git_read,
};
use herdr_prefs::{LayoutTemplate, Settings, Store as PrefsStore};
use herdr_sidebar_info::{
    Collector as SidebarCollector, Entry as SidebarInfoEntry, PaneSnapshot, PublishedSnapshot,
    TabSnapshot, WorkspaceSnapshot,
};
use herdr_terminal_view::{TerminalEvent, TerminalView, colors::TerminalColors};
use herdr_workspace::doc::{DocLoad, STATE_DOC, Space, Tab, WorkspaceDoc};
use herdr_workspace::geometry::{Direction, Rect, SplitDirection};
use herdr_workspace::identity::{IdentityGuard, TargetId};
use herdr_workspace::layout::Layout;
use herdr_workspace::machine::{CoreInfo, MachineInfo};
use herdr_workspace::merge::merge;
use herdr_workspace::prefix::{PrefixMachine, direct_keys_for_platform};
use herdr_workspace::projection::{AgentFilter, AppProjection, live_space_cwd};
use herdr_workspace::snapshot::{
    ApplyOutcome, Event, EventKind, TerminalSnapshot, snapshot_from_list, snapshot_from_subscribe,
};
use herdr_workspace::terminal::Terminal;
use herdr_workspace::toasts::{NoticeKind, StatusTransitionTracker, ToastContext, ToastQueue};
use serde_json::Value;
use tokio::runtime::Handle as TokioHandle;
use uuid::Uuid;

use crate::state::{
    CancelMode, ChangesProps, ClearPane, ClosePane, CloseTab, CloseWorkspace, ConnectionState,
    ContextMenuKind, CopyMode, CoreRuntimeInfo, CyclePaneNext, CyclePanePrevious, DetailsProps,
    DialogKind, DialogState, EnterResizeMode, Find, FindNext, FindPrevious, FocusPaneDown,
    FocusPaneLeft, FocusPaneRight, FocusPaneUp, NetworkInviteRow, NetworkMemberRow,
    NetworkStatusInfo, NewSshWorkspace, NewTab, NewWorkspace, NextTab, NextWorkspace,
    OpenAttention, OpenCommandPalette, OpenPlainWindow, OpenSettings, PaletteItem, PaletteProps,
    PaneGridProps, PaneViewCard, PlainProps, PreviousTab, PreviousWorkspace, Quit, ReconnectCore,
    ReminderItem, RemindersProps, RenamePane, RenameTab, RenameWorkspace, RestartCore,
    SaveLayoutTemplate, SettingsProps, SettingsSection, ShortcutEntry, ShortcutPanelProps,
    SidebarProps, SplitHorizontal, SplitVertical, TabBarProps, ToastItem, ToggleChanges,
    ToggleDetails, ToggleReminders, ToggleShortcutPanel, ToggleSidebar, ToggleZenMode, ToggleZoom,
    UiAction, UiCommandSink, UiTheme, WorkspacePicker,
};

/// Connection & subscription events pushed into GPUI windows from the Tokio supervisor.
#[derive(Clone)]
pub enum WindowCoreEvent {
    Connecting,
    Connected {
        epoch: u64,
        client: Arc<CoreClient>,
        version: String,
        snapshot_value: Value,
    },
    Subscription(SubscriptionMessage),
    Disconnected {
        epoch: u64,
        reason: String,
    },
}

/// Platform callbacks supplied by the `herdr-ui` binary crate.
#[derive(Clone)]
pub struct AppPlatformHooks {
    pub on_reconnect: Arc<dyn Fn() + Send + Sync>,
    pub on_notify: Arc<dyn Fn(String, String) + Send + Sync>,
    pub on_open_plain: Arc<dyn Fn(&mut App) + Send + Sync>,
    pub on_open_full: Arc<dyn Fn(&mut App) + Send + Sync>,
    pub on_quit: Arc<dyn Fn(&mut App) + Send + Sync>,
}

impl Default for AppPlatformHooks {
    fn default() -> Self {
        Self {
            on_reconnect: Arc::new(|| {}),
            on_notify: Arc::new(|_, _| {}),
            on_open_plain: Arc::new(|_| {}),
            on_open_full: Arc::new(|_| {}),
            on_quit: Arc::new(|_| {}),
        }
    }
}

/// Launch parameters for [`MainWindow`].
#[derive(Clone)]
pub struct MainWindowConfig {
    pub tokio: TokioHandle,
    pub target: CoreTarget,
    pub prefs: Arc<PrefsStore>,
    pub hooks: AppPlatformHooks,
}

/// Launch parameters for [`PlainWindow`].
#[derive(Clone)]
pub struct PlainWindowConfig {
    pub tokio: TokioHandle,
    pub target: CoreTarget,
    pub prefs: Arc<PrefsStore>,
    pub hooks: AppPlatformHooks,
}

/// Root workspace window entity driving core synchronization, split panes,
/// panels, dialogs, settings, prefix chords, and toast notifications.
pub struct MainWindow {
    tokio: TokioHandle,
    prefs: Arc<PrefsStore>,
    hooks: AppPlatformHooks,
    focus: FocusHandle,

    client: Option<Arc<CoreClient>>,
    epoch: u64,
    identity: IdentityGuard,
    connection: ConnectionState,
    snapshot: Arc<TerminalSnapshot>,
    doc: WorkspaceDoc,
    doc_base: WorkspaceDoc,
    doc_version: u64,
    doc_in_flight: bool,
    doc_dirty: bool,
    projection: AppProjection,

    settings: Settings,
    themes: HerdrThemes,
    theme: UiTheme,
    prefix: PrefixMachine,
    toasts: ToastQueue,
    active_toast: Option<ToastItem>,
    status_tracker: StatusTransitionTracker,

    sidebar_open: bool,
    sidebar_width: f32,
    details_open: bool,
    changes_open: bool,
    reminders_open: bool,
    shortcuts_open: bool,
    shortcuts_filter: String,
    shortcuts_filtering: bool,
    zen_mode: bool,
    palette_open: bool,
    palette_query: String,
    palette_selected: usize,
    settings_open: bool,
    settings_section: SettingsSection,
    settings_busy: bool,
    settings_status: Option<String>,

    agent_filter: AgentFilter,
    agents_grouped: bool,
    sidebar_filter_open: bool,
    sidebar_filter_query: String,
    sidebar_menu_open: bool,
    tab_menu_open: bool,
    collapsed_machines: BTreeSet<String>,
    unread_panes: Vec<String>,
    selected_agent: Option<String>,
    context_menu: Option<ContextMenuKind>,
    dialog: DialogState,

    panes: BTreeMap<String, Entity<TerminalView>>,
    attaching: BTreeSet<String>,
    attach_backoff: BTreeMap<String, Instant>,
    terminal_subs: BTreeMap<String, Subscription>,
    pane_bounds: Size<Pixels>,
    last_title: String,

    collector: Option<SidebarCollector>,
    sidebar_entries: BTreeMap<String, SidebarInfoEntry>,

    changes_repo: Option<String>,
    changes_loading: bool,
    changes_error: Option<String>,
    changes_data: Changes,
    changes_commits: Vec<Commit>,
    changes_commit: Option<String>,
    changes_file: Option<String>,
    changes_layout: DiffLayout,
    changes_diff: Option<Diff>,
    changes_highlighted: Option<HighlightedDiff>,
    changes_query: String,
    changes_search: Option<SearchResults>,
    changes_generation: u64,

    core_runtime: CoreRuntimeInfo,
    templates: Vec<TemplateInfo>,
    layout_templates: Vec<LayoutTemplate>,
    machines: Vec<MachineInfo>,
    network: NetworkStatusInfo,
    reminders: Vec<ReminderItem>,

    _tick_task: Task<()>,
    _appearance_sub: Option<Subscription>,
}

impl MainWindow {
    pub fn new(config: MainWindowConfig, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let settings = config.prefs.settings();
        let layout_templates = config.prefs.layout_templates();
        let system_dark = matches!(
            window.appearance(),
            WindowAppearance::Dark | WindowAppearance::VibrantDark
        );
        let (themes, theme) = resolve_themes(&settings, system_dark, window.is_window_active());
        themes.sync_to(cx);

        let socket_path = resolve_socket_path(&config.target)
            .map(|p| p.display().to_string())
            .unwrap_or_default();
        let hc_binary = herdr_core_client::resolve_hc_binary(config.target.hc_bin.as_deref())
            .map(|p| p.display().to_string())
            .unwrap_or_default();

        let session_name = config
            .target
            .session
            .clone()
            .unwrap_or_else(|| "default".into());
        let collector = {
            let _guard = config.tokio.enter();
            let process_info = Arc::new(|_, _| Box::pin(async { Ok(None) }) as _);
            Some(SidebarCollector::new(process_info))
        };

        let weak = cx.weak_entity();
        let tick_task = cx.spawn(async move |_, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(250))
                    .await;
                let keep_going = weak
                    .update(cx, |this, cx| {
                        this.on_tick(cx);
                    })
                    .is_ok();
                if !keep_going {
                    break;
                }
            }
        });

        let focus = cx.focus_handle();
        let appearance_sub = Some(cx.observe_window_appearance(window, |this, window, cx| {
            this.refresh_theme(window, cx);
        }));

        let agent_filter = match settings.agent_view.as_str() {
            "attention" | "needs_attention" => AgentFilter::NeedsAttention,
            "working" => AgentFilter::Working,
            "workspace" | "this_workspace" => AgentFilter::ThisWorkspace,
            _ => AgentFilter::All,
        };

        let mut win = Self {
            tokio: config.tokio,
            prefs: config.prefs,
            hooks: config.hooks,
            focus,
            client: None,
            epoch: 0,
            identity: IdentityGuard::new(TargetId(1)),
            connection: ConnectionState::Connecting,
            snapshot: Arc::new(TerminalSnapshot::empty()),
            doc: WorkspaceDoc::new(),
            doc_base: WorkspaceDoc::new(),
            doc_version: 0,
            doc_in_flight: false,
            doc_dirty: false,
            projection: AppProjection::default(),
            settings,
            themes,
            theme,
            prefix: PrefixMachine::default(),
            toasts: ToastQueue::new(),
            active_toast: None,
            status_tracker: StatusTransitionTracker::default(),
            sidebar_open: true,
            sidebar_width: 248.0,
            details_open: false,
            changes_open: false,
            reminders_open: false,
            shortcuts_open: false,
            shortcuts_filter: String::new(),
            shortcuts_filtering: false,
            zen_mode: false,
            palette_open: false,
            palette_query: String::new(),
            palette_selected: 0,
            settings_open: false,
            settings_section: SettingsSection::default(),
            settings_busy: false,
            settings_status: None,
            agent_filter,
            agents_grouped: true,
            sidebar_filter_open: false,
            sidebar_filter_query: String::new(),
            sidebar_menu_open: false,
            tab_menu_open: false,
            collapsed_machines: BTreeSet::new(),
            unread_panes: Vec::new(),
            selected_agent: None,
            context_menu: None,
            dialog: DialogState::default(),
            panes: BTreeMap::new(),
            attaching: BTreeSet::new(),
            attach_backoff: BTreeMap::new(),
            terminal_subs: BTreeMap::new(),
            pane_bounds: Size::new(px(900.0), px(700.0)),
            last_title: String::new(),
            collector,
            sidebar_entries: BTreeMap::new(),
            changes_repo: None,
            changes_loading: false,
            changes_error: None,
            changes_data: Changes::default(),
            changes_commits: Vec::new(),
            changes_commit: None,
            changes_file: None,
            changes_layout: DiffLayout::Unified,
            changes_diff: None,
            changes_highlighted: None,
            changes_query: String::new(),
            changes_search: None,
            changes_generation: 0,
            core_runtime: CoreRuntimeInfo {
                connected: false,
                version: String::new(),
                session: session_name,
                socket_path,
                hc_binary,
                uptime_secs: 0,
                terminal_count: 0,
                machine_count: 0,
                last_error: None,
            },
            templates: Vec::new(),
            layout_templates,
            machines: Vec::new(),
            network: NetworkStatusInfo::default(),
            reminders: Vec::new(),
            _tick_task: tick_task,
            _appearance_sub: appearance_sub,
        };
        win.recompute_projection(window);
        win
    }

    /// Applies an event sent from the background `CoreSupervisor`.
    pub fn apply_core_event(
        &mut self,
        event: WindowCoreEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            WindowCoreEvent::Connecting => {
                if !matches!(self.connection, ConnectionState::Connected { .. }) {
                    self.connection = ConnectionState::Connecting;
                }
            }
            WindowCoreEvent::Connected {
                epoch,
                client,
                version,
                snapshot_value,
            } => {
                self.epoch = epoch;
                self.identity.reconnect();
                self.attach_backoff.clear();
                self.doc_in_flight = false;
                self.doc_dirty = false;
                self.client = Some(Arc::clone(&client));
                let hello = client.hello_info();
                let core = CoreInfo {
                    id: hello.core.id.clone(),
                    name: hello.core.name.clone(),
                };
                self.connection = ConnectionState::Connected {
                    core: core.clone(),
                    version: version.clone(),
                };
                self.core_runtime.connected = true;
                self.core_runtime.version = version;
                self.core_runtime.last_error = None;

                match snapshot_from_subscribe(&snapshot_value) {
                    Ok(snap) => {
                        self.snapshot = Arc::new(snap.with_core(core));
                        self.core_runtime.terminal_count = self.snapshot.len();
                    }
                    Err(err) => {
                        tracing::warn!(%err, "failed decoding initial events.subscribe snapshot");
                    }
                }

                self.recompute_projection(window);
                self.load_doc_and_bootstrap(Arc::clone(&client), cx);
                self.refresh_runtime_metadata(client, cx);
                self.reconcile_attachments(window, cx);
            }
            WindowCoreEvent::Subscription(msg) => {
                self.fold_subscription_message(msg, window, cx);
            }
            WindowCoreEvent::Disconnected { epoch, reason } => {
                if epoch >= self.epoch {
                    self.client = None;
                    self.core_runtime.connected = false;
                    self.core_runtime.last_error = Some(reason.clone());
                    self.connection = ConnectionState::Reconnecting { reason };
                    self.update_window_title(window);
                }
            }
        }
        cx.notify();
    }

    fn fold_subscription_message(
        &mut self,
        msg: SubscriptionMessage,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match msg {
            SubscriptionMessage::Heartbeat => return,
            SubscriptionMessage::Missed { seq, terminals } => {
                if let Ok(val) = serde_json::to_value(serde_json::json!({
                    "seq": seq,
                    "terminals": terminals,
                })) && let Ok(mut snap) = snapshot_from_subscribe(&val)
                {
                    if let Some(core) = self.snapshot.core().cloned() {
                        snap = snap.with_core(core);
                    }
                    snap = snap.with_machines(self.machines.clone());
                    self.snapshot = Arc::new(snap);
                }
            }
            SubscriptionMessage::Event(ev) => {
                if let Ok(val) = serde_json::to_value(&ev)
                    && let Ok(parsed) = Event::parse(&val)
                {
                    if parsed.kind == EventKind::Doc {
                        if parsed.doc_name.as_deref().is_none_or(|n| n == STATE_DOC)
                            && let Some(client) = self.client.clone()
                        {
                            self.load_doc_and_bootstrap(client, cx);
                        }
                        return;
                    }
                    let mut next = (*self.snapshot).clone();
                    match next.apply(&parsed) {
                        ApplyOutcome::Changed => {
                            self.snapshot = Arc::new(next);
                        }
                        ApplyOutcome::Missed => {
                            if let Some(client) = self.client.clone() {
                                self.refresh_terminal_list(client, cx);
                            }
                            return;
                        }
                        ApplyOutcome::Unchanged | ApplyOutcome::Stale => return,
                    }
                }
            }
        }

        self.core_runtime.terminal_count = self.snapshot.len();
        self.observe_status_transitions();
        self.prune_dead_panes();
        self.recompute_projection(window);
        self.sync_attached_directories(cx);
        if self.changes_open && self.active_repo_dir() != self.changes_repo {
            self.refresh_changes(cx);
        }
        self.reconcile_attachments(window, cx);
        cx.notify();
    }

    fn observe_status_transitions(&mut self) {
        let mut pane_spaces = BTreeMap::new();
        for space in self.doc.spaces() {
            for pane in space.all_panes() {
                pane_spaces.insert(pane.to_owned(), space.id.clone());
            }
        }
        let notices = self
            .status_tracker
            .observe(&self.snapshot, &pane_spaces, Instant::now());
        for notice in notices {
            if !self.unread_panes.contains(&notice.pane_id) {
                self.unread_panes.push(notice.pane_id.clone());
            }
            if notice.kind == NoticeKind::NeedsAttention || notice.kind == NoticeKind::Finished {
                let state = self
                    .snapshot
                    .terminal(&notice.pane_id)
                    .and_then(Terminal::program_state);
                self.reminders.retain(|r| r.pane_id != notice.pane_id);
                self.reminders.insert(
                    0,
                    ReminderItem {
                        id: format!("{}-{}", notice.pane_id, self.reminders.len() + 1),
                        pane_id: notice.pane_id.clone(),
                        space_id: notice.space_id.clone(),
                        title: notice.title.clone(),
                        body: notice.body.clone(),
                        program_state: state,
                        unread: true,
                    },
                );
            }
            self.toasts.receive(notice);
        }
    }

    fn prune_dead_panes(&mut self) {
        let mut stale = Vec::new();
        for pane in self.panes.keys() {
            if !self.snapshot.contains(pane) {
                stale.push(pane.clone());
            }
        }
        for pane in stale {
            self.panes.remove(&pane);
            self.terminal_subs.remove(&pane);
            self.attaching.remove(&pane);
            self.attach_backoff.remove(&pane);
        }
    }

    fn load_doc_and_bootstrap(&mut self, client: Arc<CoreClient>, cx: &mut Context<Self>) {
        let rt = self.tokio.clone();
        let stamp = self.identity.stamp();
        cx.spawn(async move |this, cx| {
            let res = rt
                .spawn(async move { client.doc_get(STATE_DOC, None).await })
                .await;
            let _ = this.update_in(cx, |win, window, cx| {
                if win.identity.check(stamp).is_err() || win.doc_in_flight || win.doc_dirty {
                    return;
                }
                match res {
                    Ok(Ok(doc_res)) => {
                        match WorkspaceDoc::decode(doc_res.version, &doc_res.value) {
                            Ok(DocLoad::Found { mut doc, .. }) => {
                                if doc_res.version <= win.doc_version
                                    && !win.doc.spaces().is_empty()
                                {
                                    return;
                                }
                                doc.normalize();
                                win.doc = doc.clone();
                                win.doc_base = doc;
                                win.doc_version = doc_res.version;
                            }
                            Ok(DocLoad::Absent { version }) => {
                                win.doc_version = version;
                                win.bootstrap_default_workspace(window, cx);
                                return;
                            }
                            Err(_) => {
                                win.doc_version = doc_res.version;
                                win.bootstrap_default_workspace(window, cx);
                                return;
                            }
                        }
                    }
                    Ok(Err(err)) => {
                        tracing::warn!(%err, "doc.get failed for state doc");
                        if win.doc.spaces().is_empty() {
                            win.bootstrap_default_workspace(window, cx);
                        }
                        return;
                    }
                    Err(err) => {
                        tracing::warn!(%err, "doc.get task failed");
                        return;
                    }
                }
                if win.doc.spaces().is_empty() {
                    win.bootstrap_default_workspace(window, cx);
                    return;
                }
                win.recompute_projection(window);
                win.reconcile_attachments(window, cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn upsert_terminal_record(&mut self, rec: &TerminalRecord) {
        if let Ok(val) = serde_json::to_value(rec)
            && let Ok(term) = serde_json::from_value::<Terminal>(val)
        {
            let mut next = (*self.snapshot).clone();
            next.upsert(term);
            self.snapshot = Arc::new(next);
            self.core_runtime.terminal_count = self.snapshot.len();
        }
    }

    fn bootstrap_default_workspace(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let live_terms: Vec<Terminal> = self
            .snapshot
            .terminals()
            .iter()
            .filter(|t| t.is_live())
            .cloned()
            .collect();
        if !live_terms.is_empty() {
            let mut doc = WorkspaceDoc::new();
            let mut grouped: Vec<(Option<String>, String, String, Vec<Terminal>)> = Vec::new();
            for term in live_terms {
                let machine = term.machine().map(str::to_owned);
                let space_label = term.labels.get("herdr.space").map(String::as_str);
                let group_key = space_label
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned)
                    .or_else(|| (!term.cwd.is_empty()).then(|| term.cwd.clone()))
                    .unwrap_or_else(|| term.address.clone());
                let where_name = term
                    .labels
                    .get("where")
                    .and_then(|w| w.split(" / ").next())
                    .map(str::trim)
                    .filter(|s| !s.is_empty() && *s != "~")
                    .map(str::to_owned);
                let display_name = where_name
                    .or_else(|| derive_space_name("", &term.cwd, machine.as_deref()))
                    .unwrap_or_else(|| term.display_title().to_owned());
                if let Some(existing) = grouped
                    .iter_mut()
                    .find(|(m, k, _, _)| m == &machine && k == &group_key)
                {
                    existing.3.push(term);
                } else {
                    grouped.push((machine, group_key, display_name, vec![term]));
                }
            }

            let mut first_id: Option<String> = None;
            for (machine, _key, base_name, terms) in grouped {
                let space_id = Uuid::new_v4().to_string();
                let mut space = Space::new(&space_id, base_name);
                space.machine.clone_from(&machine);
                for (idx, term) in terms.iter().enumerate() {
                    space.push_tab(Tab::single(
                        Uuid::new_v4().to_string(),
                        (idx + 1).to_string(),
                        term.address.clone(),
                    ));
                }
                if let Some(first_tab) = space.tabs.first().map(|t| t.id.clone()) {
                    space.select_tab(&first_tab);
                }
                if doc.push_space(space).is_ok() && first_id.is_none() {
                    first_id = Some(space_id);
                }
            }
            doc.active_space = first_id;
            doc.normalize();
            self.doc = doc.clone();
            self.recompute_projection(window);
            self.reconcile_attachments(window, cx);
            self.persist_doc(doc, cx);
            cx.notify();
            return;
        }
        let Some(client) = self.client.clone() else {
            return;
        };
        let rt = self.tokio.clone();
        let cwd = std::env::current_dir()
            .ok()
            .map(|p| p.display().to_string());
        cx.spawn(async move |this, cx| {
            let run_res = rt
                .spawn(async move {
                    client
                        .terminal_run(&RunParams {
                            cwd,
                            ..Default::default()
                        })
                        .await
                })
                .await;
            if let Ok(Ok(record)) = run_res {
                let _ = this.update_in(cx, |win, window, cx| {
                    win.upsert_terminal_record(&record);
                    let space_id = Uuid::new_v4().to_string();
                    let name = derive_space_name("", &record.cwd, None)
                        .unwrap_or_else(|| "Workspace".into());
                    let mut space = Space::new(&space_id, name);
                    space.push_tab(Tab::single(
                        Uuid::new_v4().to_string(),
                        "1",
                        record.address.clone(),
                    ));
                    let mut doc = win.doc.clone();
                    if doc.push_space(space).is_ok() {
                        doc.active_space = Some(space_id);
                        win.doc = doc.clone();
                        win.recompute_projection(window);
                        win.reconcile_attachments(window, cx);
                        win.persist_doc(doc, cx);
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn persist_doc(&mut self, ours: WorkspaceDoc, cx: &mut Context<Self>) {
        let Some(client) = self.client.clone() else {
            return;
        };
        if self.doc_in_flight {
            self.doc_dirty = true;
            return;
        }
        self.doc_in_flight = true;
        self.doc_dirty = false;
        let base = self.doc_base.clone();
        let expected_version = self.doc_version;
        let rt = self.tokio.clone();
        let stamp = self.identity.stamp();
        cx.spawn(async move |this, cx| {
            let res = rt
                .spawn(async move {
                    match client
                        .doc_set(STATE_DOC, ours.to_value(), expected_version, None)
                        .await
                    {
                        Ok(set_res) => Ok((set_res, ours)),
                        Err(err) if err.is_conflict() => {
                            let mut last_written = ours.clone();
                            let set_res = client
                                .doc_update_with_retry(STATE_DOC, None, 4, |existing| {
                                    let next = resolve_doc_for_write(&base, &ours, existing);
                                    last_written = next.clone();
                                    next.to_value()
                                })
                                .await?;
                            Ok((set_res, last_written))
                        }
                        Err(err) => Err(err),
                    }
                })
                .await;
            let _ = this.update_in(cx, |win, window, cx| {
                if win.identity.check(stamp).is_err() {
                    return;
                }
                win.doc_in_flight = false;
                match res {
                    Ok(Ok((set_res, written))) => {
                        win.doc_version = set_res.version;
                        win.doc_base = written.clone();
                        if !win.doc_dirty && written != win.doc {
                            win.doc = written;
                            win.recompute_projection(window);
                            win.reconcile_attachments(window, cx);
                        }
                    }
                    Ok(Err(err)) => {
                        tracing::warn!(%err, "failed persisting workspace state doc");
                    }
                    Err(err) => {
                        tracing::warn!(%err, "persist workspace doc task failed");
                    }
                }
                if win.doc_dirty {
                    win.doc_dirty = false;
                    let latest = win.doc.clone();
                    win.persist_doc(latest, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn refresh_terminal_list(&mut self, client: Arc<CoreClient>, cx: &mut Context<Self>) {
        let rt = self.tokio.clone();
        let stamp = self.identity.stamp();
        cx.spawn(async move |this, cx| {
            let res = rt
                .spawn(async move { client.terminal_list(true, None, None).await })
                .await;
            if let Ok(Ok(list_res)) = res
                && let Ok(val) = serde_json::to_value(list_res)
            {
                let _ = this.update_in(cx, |win, window, cx| {
                    if win.identity.check(stamp).is_err() {
                        return;
                    }
                    if let Ok(mut snap) = snapshot_from_list(&val) {
                        if let Some(core) = win.snapshot.core().cloned() {
                            snap = snap.with_core(core);
                        }
                        if snap.machines().is_empty() {
                            snap = snap.with_machines(win.machines.clone());
                        }
                        win.snapshot = Arc::new(snap);
                        win.core_runtime.terminal_count = win.snapshot.len();
                        win.recompute_projection(window);
                        win.reconcile_attachments(window, cx);
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }

    fn refresh_runtime_metadata(&mut self, client: Arc<CoreClient>, cx: &mut Context<Self>) {
        let rt = self.tokio.clone();
        let stamp = self.identity.stamp();
        cx.spawn(async move |this, cx| {
            let meta = rt
                .spawn(async move {
                    let status = client.server_status().await.ok();
                    let templates = client.templates_list().await.ok();
                    let machines = client.machine_list().await.ok();
                    let net_status = client.network_status().await.ok();
                    let net_invites = client.network_invite_list().await.ok();
                    (status, templates, machines, net_status, net_invites)
                })
                .await;
            let Ok((status, templates, machines, net_status, net_invites)) = meta else {
                return;
            };
            let _ = this.update(cx, |win, cx| {
                if win.identity.check(stamp).is_err() {
                    return;
                }
                if let Some(st) = status {
                    win.core_runtime.version = st.version;
                    win.core_runtime.uptime_secs = st.uptime_ms / 1000;
                    win.core_runtime.terminal_count = st.live + st.finished;
                }
                if let Some(tpl) = templates {
                    win.templates = tpl.templates;
                }
                if let Some(list) = machines {
                    win.machines = list
                        .machines
                        .into_iter()
                        .map(convert_machine_view)
                        .collect();
                    win.core_runtime.machine_count = win.machines.len();
                    let snap = (*win.snapshot).clone().with_machines(win.machines.clone());
                    win.snapshot = Arc::new(snap);
                }
                if let Some(net) = net_status {
                    win.network.enabled = net.joined;
                    win.network.admin = net.admin.unwrap_or(false);
                    win.network.node_id = net.own_key.unwrap_or_default();
                    win.network.relay_state = net.relay_state.clone().unwrap_or_default();
                    win.network.relay_url = net
                        .relays
                        .iter()
                        .find_map(|relay| {
                            relay.as_str().map(str::to_owned).or_else(|| {
                                relay.get("url").and_then(Value::as_str).map(str::to_owned)
                            })
                        })
                        .or(net.relay_state)
                        .unwrap_or_default();
                    win.network.members = net
                        .members
                        .into_iter()
                        .map(|m| NetworkMemberRow {
                            key: m.key,
                            name: m.name,
                            admin: m.admin,
                            is_self: m.is_self,
                            blocked: m.blocked,
                            inbound: m.inbound,
                            outbound: m.outbound,
                            expires_at: m.expires_at,
                        })
                        .collect();
                    for blocked in net.blocked {
                        if let Some(member) = win
                            .network
                            .members
                            .iter_mut()
                            .find(|m| m.key == blocked.key)
                        {
                            member.blocked = true;
                        } else {
                            win.network.members.push(NetworkMemberRow {
                                key: blocked.key,
                                name: blocked.name.unwrap_or_else(|| "Blocked device".into()),
                                admin: false,
                                is_self: false,
                                blocked: true,
                                inbound: String::new(),
                                outbound: String::new(),
                                expires_at: None,
                            });
                        }
                    }
                }
                if let Some(inv) = net_invites {
                    win.network.invites = inv
                        .invites
                        .into_iter()
                        .filter_map(|v| {
                            let id = v.get("id")?.as_str()?.to_owned();
                            let name = v
                                .get("name")
                                .and_then(Value::as_str)
                                .unwrap_or("Invite")
                                .to_owned();
                            let token = v.get("token").and_then(Value::as_str).map(str::to_owned);
                            let ephemeral =
                                v.get("ephemeral").and_then(Value::as_bool).unwrap_or(false);
                            let expires_at = v.get("expires_at").and_then(Value::as_u64);
                            Some(NetworkInviteRow {
                                id,
                                name,
                                token,
                                ephemeral,
                                expires_at,
                            })
                        })
                        .collect();
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn reconcile_attachments(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let Some(client) = self.client.clone() else {
            return;
        };
        let Some(active) = self.projection.active_space() else {
            return;
        };
        let now = Instant::now();
        let needed: Vec<String> = active
            .panes
            .iter()
            .filter(|p| {
                p.is_live
                    && !self.panes.contains_key(&p.address)
                    && !self.attaching.contains(&p.address)
                    && self
                        .attach_backoff
                        .get(&p.address)
                        .is_none_or(|until| now >= *until)
            })
            .map(|p| p.address.clone())
            .collect();

        for address in needed {
            self.attaching.insert(address.clone());
            let client = Arc::clone(&client);
            let rt = self.tokio.clone();
            let stamp = self.identity.stamp();
            let weak = cx.weak_entity();
            let cwd = self
                .snapshot
                .terminal(&address)
                .map(|t| t.cwd.clone())
                .unwrap_or_default();
            let settings = self.settings.clone();
            let colors = TerminalColors::from_herdr(self.current_herdr_theme());

            cx.spawn(async move |_, cx| {
                let attach_address = address.clone();
                let attach_client = Arc::clone(&client);
                let attach_res = rt
                    .spawn(async move {
                        attach_client
                            .terminal_attach(&AttachParams {
                                terminal: attach_address,
                                cols: 80,
                                rows: 24,
                                history: 20_000,
                                observe: false,
                                resize_notifications: true,
                                size_control: true,
                                resumed: false,
                                display: None,
                                caller: None,
                            })
                            .await
                            .map(|(_, stream)| stream)
                    })
                    .await;
                let Ok(Ok(stream)) = attach_res else {
                    if let Ok(Err(ref err)) = attach_res {
                        tracing::warn!(terminal = %address, %err, "terminal.attach failed");
                    }
                    let _ = weak.update(cx, |win, _| {
                        win.attaching.remove(&address);
                        win.attach_backoff
                            .insert(address, Instant::now() + Duration::from_secs(3));
                    });
                    return;
                };

                let _ = weak.update_in(cx, |win, window, cx| {
                    win.attaching.remove(&address);
                    win.attach_backoff.remove(&address);
                    if win.identity.check(stamp).is_err() || win.panes.contains_key(&address) {
                        return;
                    }
                    tracing::info!(terminal = %address, "attached terminal");
                    let view = cx.new(|cx| {
                        let mut tv = TerminalView::new(stream, settings, colors, window, cx);
                        tv.set_prefix(None);
                        tv.set_core_client(Arc::clone(&client));
                        if !cwd.is_empty() {
                            tv.set_directory(cwd, std::env::var_os("HOME").map(Into::into));
                        }
                        tv
                    });
                    let sub = cx.subscribe(&view, {
                        let addr = address.clone();
                        move |win, _entity, event: &TerminalEvent, cx| match event {
                            TerminalEvent::Title(_) => cx.notify(),
                            TerminalEvent::Closed => {
                                win.unread_panes.retain(|p| p != &addr);
                                cx.notify();
                            }
                            _ => {}
                        }
                    });
                    win.panes.insert(address.clone(), view);
                    win.terminal_subs.insert(address, sub);
                    win.focus_active_terminal(window, cx);
                    cx.notify();
                });
            })
            .detach();
        }
    }

    fn focus_active_terminal(&self, window: &mut Window, cx: &mut App) {
        if self.palette_open
            || self.dialog.kind.is_some()
            || self.settings_open
            || self.sidebar_filter_open
        {
            return;
        }
        if let Some(focused) = self
            .projection
            .active_space()
            .and_then(|s| s.focused_pane.as_ref())
            && let Some(entity) = self.panes.get(focused)
        {
            entity.update(cx, |tv, cx| tv.focus(window, cx));
        }
    }

    fn current_herdr_theme(&self) -> &herdr_design::HerdrTheme {
        if self.theme.is_dark {
            &self.themes.dark
        } else {
            &self.themes.light
        }
    }

    fn refresh_theme(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let system_dark = matches!(
            window.appearance(),
            WindowAppearance::Dark | WindowAppearance::VibrantDark
        );
        let (themes, ui_theme) =
            resolve_themes(&self.settings, system_dark, window.is_window_active());
        themes.sync_to(cx);
        let term_colors = TerminalColors::from_herdr(if ui_theme.is_dark {
            &themes.dark
        } else {
            &themes.light
        });
        for tv in self.panes.values() {
            tv.update(cx, |view, cx| {
                view.set_settings(self.settings.clone(), term_colors.clone(), cx);
            });
        }
        self.themes = themes;
        self.theme = ui_theme;
        cx.notify();
    }

    fn sync_attached_directories(&self, cx: &mut Context<Self>) {
        let home: Option<std::path::PathBuf> = std::env::var_os("HOME").map(Into::into);
        for (addr, tv) in &self.panes {
            if let Some(term) = self.snapshot.terminal(addr)
                && !term.cwd.trim().is_empty()
            {
                let cwd = term.cwd.clone();
                let home = home.clone();
                tv.update(cx, |view, _| view.set_directory(cwd, home));
            }
        }
    }

    fn on_tick(&mut self, cx: &mut Context<Self>) {
        if let Some(collector) = &self.collector
            && let Some(pub_snap) = collector.latest()
            && pub_snap.target_id == self.epoch
            && self.sidebar_entries != pub_snap.entries
        {
            self.sidebar_entries = pub_snap.entries.clone();
            cx.notify();
        }

        let visible_panes: Vec<String> = self
            .projection
            .active_space()
            .map(|s| s.panes.iter().map(|p| p.address.clone()).collect())
            .unwrap_or_default();
        let active_space_id = self.projection.active_space_id.as_deref().unwrap_or("");
        let delivery =
            herdr_workspace::toasts::ToastDelivery::from_setting(&self.settings.toast.delivery);
        let delay = Duration::from_secs(self.settings.toast.delay_seconds.max(0) as u64);
        let tick = self.toasts.tick(
            Instant::now(),
            &ToastContext {
                snapshot: Some(&self.snapshot),
                active_space_id,
                visible_panes: &visible_panes,
                window_active: self.theme.window_active,
                delivery,
                delay,
            },
        );
        for sys in tick.system {
            (self.hooks.on_notify)(sys.title, sys.body);
        }
        let next_toast = tick.in_app.map(|t| {
            let attention = t.notice.kind == NoticeKind::NeedsAttention;
            let kind_label = match &t.notice.kind {
                NoticeKind::NeedsAttention => "Attention".into(),
                NoticeKind::Finished => "Finished".into(),
                NoticeKind::OutputMatched => "Match".into(),
                NoticeKind::UpdateInstalled => "Update".into(),
                NoticeKind::Other(s) => s.clone(),
            };
            ToastItem {
                title: t.notice.title,
                body: t.notice.body,
                kind_label,
                attention,
                position: self.settings.toast.position.clone(),
                space_id: t.notice.space_id,
                pane_id: t.notice.pane_id,
            }
        });
        if next_toast != self.active_toast {
            self.active_toast = next_toast;
            cx.notify();
        }
    }

    fn recompute_projection(&mut self, window: &mut Window) {
        self.projection = AppProjection::build(&self.doc, &self.snapshot, &self.unread_panes);
        self.sync_sidebar_collector();
        self.update_window_title(window);
    }

    fn sync_sidebar_collector(&self) {
        let Some(collector) = &self.collector else {
            return;
        };
        let workspaces = self
            .doc
            .spaces()
            .iter()
            .map(|space| {
                let checkout_path = live_space_cwd(space, &self.snapshot).unwrap_or_default();
                let pane_snapshot = |addr: &str| PaneSnapshot {
                    id: addr.to_owned(),
                    terminal_id: addr.to_owned(),
                    cwd: self
                        .snapshot
                        .terminal(addr)
                        .map(|t| t.cwd.clone())
                        .unwrap_or_default(),
                };
                let tabs = if space.tabs.is_empty() {
                    vec![TabSnapshot {
                        id: space.id.clone(),
                        panes: space
                            .layout
                            .panes()
                            .into_iter()
                            .map(pane_snapshot)
                            .collect(),
                    }]
                } else {
                    space
                        .tabs
                        .iter()
                        .map(|tab| TabSnapshot {
                            id: tab.id.clone(),
                            panes: tab.layout.panes().into_iter().map(pane_snapshot).collect(),
                        })
                        .collect()
                };
                WorkspaceSnapshot {
                    id: space.id.clone(),
                    checkout_path,
                    tabs,
                }
            })
            .collect();
        collector.update(&PublishedSnapshot {
            target_id: self.epoch,
            ready: matches!(self.connection, ConnectionState::Connected { .. }),
            stale: false,
            workspaces,
        });
    }

    fn update_window_title(&mut self, window: &mut Window) {
        let space_name = self
            .projection
            .active_space()
            .map(|s| s.name.as_str())
            .unwrap_or("");
        let connected = matches!(self.connection, ConnectionState::Connected { .. });
        let base = if space_name.is_empty() {
            "Herdr UI".to_owned()
        } else {
            format!("{space_name} — Herdr UI")
        };
        let title = match (self.projection.total_attention > 0, connected) {
            (true, true) => format!("({}) {base}", self.projection.total_attention),
            (true, false) => format!("({}) {base} [Offline]", self.projection.total_attention),
            (false, true) => base,
            (false, false) => format!("{base} [Offline]"),
        };
        if title != self.last_title {
            window.set_window_title(&title);
            self.last_title = title;
        }
    }

    fn active_repo_dir(&self) -> Option<String> {
        let active_id = self.doc.active_space.as_deref()?;
        let space = self.doc.space(active_id)?;
        live_space_cwd(space, &self.snapshot)
    }

    fn refresh_changes(&mut self, cx: &mut Context<Self>) {
        let repo = self.active_repo_dir();
        self.changes_repo = repo.clone();
        let Some(dir) = repo else {
            self.changes_error = Some("No active workspace directory".into());
            self.changes_loading = false;
            cx.notify();
            return;
        };
        self.changes_generation += 1;
        let generation = self.changes_generation;
        self.changes_loading = true;
        self.changes_error = None;
        let rt = self.tokio.clone();
        let commit = self.changes_commit.clone();
        cx.spawn(async move |this, cx| {
            let res = rt
                .spawn(async move {
                    let changes = match commit.as_deref() {
                        Some(hash) => git_list_commit(&dir, hash).await,
                        None => git_list(&dir).await,
                    };
                    let commits = git_log(&dir).await.unwrap_or_default();
                    (changes, commits)
                })
                .await;
            let _ = this.update(cx, |win, cx| {
                if win.changes_generation != generation {
                    return;
                }
                win.changes_loading = false;
                match res {
                    Ok((Ok(changes), commits)) => {
                        let next_file = win
                            .changes_file
                            .clone()
                            .filter(|f| changes.files.iter().any(|x| &x.path == f))
                            .or_else(|| changes.files.first().map(|f| f.path.clone()));
                        win.changes_data = changes;
                        win.changes_commits = commits;
                        win.changes_file = next_file.clone();
                        win.changes_diff = None;
                        win.changes_highlighted = None;
                        win.changes_search = None;
                        if let Some(path) = next_file {
                            win.load_diff_for_file(path, cx);
                        }
                    }
                    Ok((Err(err), commits)) => {
                        win.changes_commits = commits;
                        win.changes_error = Some(err.to_string());
                    }
                    Err(err) => {
                        win.changes_error = Some(err.to_string());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn load_diff_for_file(&mut self, path: String, cx: &mut Context<Self>) {
        let Some(dir) = self.changes_repo.clone() else {
            return;
        };
        self.changes_file = Some(path.clone());
        let file = self
            .changes_data
            .files
            .iter()
            .find(|f| f.path == path)
            .cloned()
            .unwrap_or_else(|| DiffFile {
                path: path.clone(),
                ..Default::default()
            });
        let base = self.changes_data.base.clone();
        let commit = self.changes_commit.clone().unwrap_or_default();
        let generation = self.changes_generation;
        let hl_theme = if self.theme.is_dark {
            HighlightTheme::Dark
        } else {
            HighlightTheme::Light
        };
        let query = self.changes_query.clone();
        let rt = self.tokio.clone();
        cx.spawn(async move |this, cx| {
            let res = rt
                .spawn(async move {
                    let req = Request {
                        root: dir,
                        base,
                        commit,
                        file,
                    };
                    let text = git_read(&req).await?;
                    let hl = highlight(&path, text.clone(), hl_theme).await?;
                    let diff = build_diff(text).await?;
                    Ok::<_, herdr_git_diff::Error>((diff, hl))
                })
                .await;
            let _ = this.update(cx, |win, cx| {
                if win.changes_generation != generation {
                    return;
                }
                if let Ok(Ok((diff, hl))) = res {
                    win.changes_search = run_diff_search(&diff, win.changes_layout, &query);
                    win.changes_diff = Some(diff);
                    win.changes_highlighted = Some(hl);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub fn handle_ui_action(
        &mut self,
        action: UiAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action {
            UiAction::SelectSpace(space_id) => {
                self.tab_menu_open = false;
                self.sidebar_menu_open = false;
                if self.doc.space(&space_id).is_some() {
                    let mut next = self.doc.clone();
                    next.active_space = Some(space_id);
                    next.normalize();
                    self.doc = next.clone();
                    self.recompute_projection(window);
                    self.reconcile_attachments(window, cx);
                    self.focus_active_terminal(window, cx);
                    self.persist_doc(next, cx);
                    if self.changes_open {
                        self.refresh_changes(cx);
                    }
                }
            }
            UiAction::SelectTab(tab_id) => {
                self.tab_menu_open = false;
                let mut next = self.doc.clone();
                if let Some(active) = next.active_space.clone()
                    && let Some(space) = next.space_mut(&active)
                    && space.select_tab(&tab_id)
                {
                    self.doc = next.clone();
                    self.recompute_projection(window);
                    self.reconcile_attachments(window, cx);
                    self.focus_active_terminal(window, cx);
                    self.persist_doc(next, cx);
                }
            }
            UiAction::NewTabInSpace => {
                self.tab_menu_open = false;
                self.spawn_tab_in_active_space(cx);
            }
            UiAction::CloseTab(tab_id) => {
                let mut killed = Vec::new();
                let mut next = self.doc.clone();
                let mut changed = false;
                if let Some(active) = next.active_space.clone()
                    && let Some(space) = next.space_mut(&active)
                {
                    if space.tabs.is_empty() {
                        killed = space
                            .layout
                            .panes()
                            .into_iter()
                            .map(str::to_owned)
                            .collect();
                        if !killed.is_empty() {
                            space.layout = Layout::empty();
                            changed = true;
                        }
                    } else if let Some(tab) = space.remove_tab(&tab_id) {
                        killed = tab.layout.panes().into_iter().map(str::to_owned).collect();
                        changed = true;
                    }
                }
                if changed {
                    self.tab_menu_open = false;
                    self.doc = next.clone();
                    for pane in &killed {
                        self.panes.remove(pane);
                        self.terminal_subs.remove(pane);
                        self.attaching.remove(pane);
                    }
                    self.recompute_projection(window);
                    self.reconcile_attachments(window, cx);
                    self.focus_active_terminal(window, cx);
                    self.persist_doc(next, cx);
                    if let Some(client) = self.client.clone() {
                        self.tokio.spawn(async move {
                            for pane in killed {
                                let _ = client.terminal_kill(&pane).await;
                            }
                        });
                    }
                }
            }
            UiAction::PreviousTab | UiAction::NextTab => {
                self.tab_menu_open = false;
                let delta = if matches!(action, UiAction::PreviousTab) {
                    -1
                } else {
                    1
                };
                let mut next = self.doc.clone();
                if let Some(active) = next.active_space.clone()
                    && let Some(space) = next.space_mut(&active)
                    && space.cycle_tab(delta)
                {
                    self.doc = next.clone();
                    self.recompute_projection(window);
                    self.reconcile_attachments(window, cx);
                    self.focus_active_terminal(window, cx);
                    self.persist_doc(next, cx);
                }
            }
            UiAction::CreateWorkspaceOnMachine(machine) => {
                self.sidebar_menu_open = false;
                self.spawn_workspace_on_machine(machine, cx);
            }
            UiAction::PreviousSpace | UiAction::NextSpace => {
                let ids: Vec<String> = self.doc.spaces().iter().map(|s| s.id.clone()).collect();
                if let Some(cur) = self.doc.active_space.as_ref()
                    && let Some(idx) = ids.iter().position(|id| id == cur)
                    && !ids.is_empty()
                {
                    let next_idx = if matches!(action, UiAction::PreviousSpace) {
                        (idx + ids.len() - 1) % ids.len()
                    } else {
                        (idx + 1) % ids.len()
                    };
                    self.handle_ui_action(UiAction::SelectSpace(ids[next_idx].clone()), window, cx);
                }
            }
            UiAction::OpenNewWorkspaceDialog { ssh } => {
                let machine = ssh.then(|| {
                    self.machines
                        .first()
                        .map(|m| m.name.clone())
                        .unwrap_or_default()
                });
                let cwd = std::env::current_dir()
                    .ok()
                    .map(|p| p.display().to_string())
                    .unwrap_or_default();
                let kind = DialogKind::NewWorkspace {
                    name: String::new(),
                    cwd: cwd.clone(),
                    machine: machine.clone(),
                    template: None,
                    command: String::new(),
                };
                self.dialog = DialogState {
                    kind: Some(kind),
                    input: String::new(),
                    secondary_input: cwd,
                    third_input: String::new(),
                    toggle: ssh,
                    selected_option: machine,
                    error: None,
                    info: None,
                    busy: false,
                };
            }
            UiAction::CreateWorkspace {
                name,
                cwd,
                machine,
                command,
                template,
            } => {
                let Some(client) = self.client.clone() else {
                    self.dialog.busy = false;
                    self.dialog.error = Some("Not connected to herdr-core".into());
                    cx.notify();
                    return;
                };
                let rt = self.tokio.clone();
                let stamp = self.identity.stamp();
                let (argv, line) = build_run_command(template.as_deref(), command.as_deref());
                cx.spawn(async move |this, cx| {
                    let res = rt
                        .spawn(async move {
                            client
                                .terminal_run(&RunParams {
                                    argv,
                                    line,
                                    cwd: (!cwd.trim().is_empty()).then_some(cwd),
                                    on: machine.clone().filter(|m| !m.trim().is_empty()),
                                    ..Default::default()
                                })
                                .await
                                .map(|rec| (rec, machine))
                        })
                        .await;
                    let _ = this.update_in(cx, |win, window, cx| {
                        if win.identity.check(stamp).is_err() {
                            return;
                        }
                        match res {
                            Ok(Ok((rec, machine))) => {
                                win.upsert_terminal_record(&rec);
                                let id = Uuid::new_v4().to_string();
                                let clean_machine = machine.filter(|m| !m.trim().is_empty());
                                let title =
                                    derive_space_name(&name, &rec.cwd, clean_machine.as_deref())
                                        .unwrap_or_else(|| "Workspace".into());
                                let mut space = Space::new(&id, title);
                                space.custom_name = !name.trim().is_empty();
                                space.push_tab(Tab::single(
                                    Uuid::new_v4().to_string(),
                                    "1",
                                    rec.address,
                                ));
                                space.machine = clean_machine;
                                let mut next = win.doc.clone();
                                if next.push_space(space).is_ok() {
                                    next.active_space = Some(id);
                                    win.doc = next.clone();
                                    win.recompute_projection(window);
                                    win.reconcile_attachments(window, cx);
                                    win.persist_doc(next, cx);
                                }
                                win.dialog = DialogState::default();
                            }
                            Ok(Err(err)) => {
                                win.dialog.busy = false;
                                win.dialog.error = Some(err.to_string());
                            }
                            Err(err) => {
                                win.dialog.busy = false;
                                win.dialog.error = Some(err.to_string());
                            }
                        }
                        cx.notify();
                    });
                })
                .detach();
            }
            UiAction::RenameWorkspace { space_id, name } => {
                if !name.trim().is_empty() {
                    let mut next = self.doc.clone();
                    if let Some(space) = next.space_mut(&space_id) {
                        space.name = name.trim().to_owned();
                        space.custom_name = true;
                        self.doc = next.clone();
                        self.recompute_projection(window);
                        self.persist_doc(next, cx);
                    }
                }
            }
            UiAction::RenameTab { tab_id, name } => {
                if !name.trim().is_empty() {
                    let mut next = self.doc.clone();
                    if let Some(active) = next.active_space.clone()
                        && let Some(space) = next.space_mut(&active)
                    {
                        space.ensure_tabs();
                        if let Some(tab) = space.tabs.iter_mut().find(|t| t.id == tab_id) {
                            tab.name = name.trim().to_owned();
                            self.doc = next.clone();
                            self.recompute_projection(window);
                            self.persist_doc(next, cx);
                        }
                    }
                }
            }
            UiAction::DeleteWorkspace(space_id) => {
                let panes: Vec<String> = self
                    .doc
                    .space(&space_id)
                    .map(|s| s.all_panes().into_iter().map(str::to_owned).collect())
                    .unwrap_or_default();
                let mut next = self.doc.clone();
                if next.remove_space(&space_id).is_some() {
                    next.normalize();
                    self.doc = next.clone();
                    self.recompute_projection(window);
                    self.persist_doc(next, cx);
                }
                if let Some(client) = self.client.clone() {
                    self.tokio.spawn(async move {
                        for pane in panes {
                            let _ = client.terminal_kill(&pane).await;
                        }
                    });
                }
            }
            UiAction::MoveWorkspace { space_id, delta } => {
                let mut next = self.doc.clone();
                if let Some(idx) = next.space_index(&space_id) {
                    let target =
                        (idx as isize + delta).clamp(0, next.spaces.len() as isize - 1) as usize;
                    let space = next.spaces.remove(idx);
                    next.spaces.insert(target, space);
                    self.doc = next.clone();
                    self.recompute_projection(window);
                    self.persist_doc(next, cx);
                }
            }
            UiAction::FocusPane(pane_id) => {
                self.unread_panes.retain(|p| p != &pane_id);
                let mut next = self.doc.clone();
                if let Some(active) = next.active_space.clone()
                    && let Some(space) = next.space_mut(&active)
                {
                    let tab_id = space.tab_of(&pane_id).map(|t| t.id.clone());
                    let switched_tab = tab_id.as_deref().is_some_and(|id| space.select_tab(id));
                    let focused = space.active_layout_mut().set_focus(&pane_id);
                    if switched_tab || focused {
                        self.doc = next.clone();
                        self.recompute_projection(window);
                        if switched_tab {
                            self.reconcile_attachments(window, cx);
                        }
                        self.focus_active_terminal(window, cx);
                        self.persist_doc(next, cx);
                    } else {
                        self.focus_active_terminal(window, cx);
                    }
                } else {
                    self.focus_active_terminal(window, cx);
                }
            }
            UiAction::ClosePane(pane_id) => {
                let mut next = self.doc.clone();
                if let Some(active) = next.active_space.clone()
                    && let Some(space) = next.space_mut(&active)
                {
                    {
                        let layout = space.active_layout_mut();
                        let _ = layout.remove(&pane_id);
                        layout.normalize();
                    }
                    if space.active_layout().is_empty()
                        && let Some(active_tab) = space.active_tab.clone()
                    {
                        let _ = space.remove_tab(&active_tab);
                    }
                    self.doc = next.clone();
                    self.panes.remove(&pane_id);
                    self.terminal_subs.remove(&pane_id);
                    self.attaching.remove(&pane_id);
                    self.recompute_projection(window);
                    self.reconcile_attachments(window, cx);
                    self.focus_active_terminal(window, cx);
                    self.persist_doc(next, cx);
                }
                if let Some(client) = self.client.clone() {
                    self.tokio.spawn(async move {
                        let _ = client.terminal_kill(&pane_id).await;
                    });
                }
            }
            UiAction::SplitPane { pane_id, direction } => {
                self.spawn_terminal_into_active_space(
                    Some((pane_id, split_to_direction(direction))),
                    None,
                    None,
                    window,
                    cx,
                );
            }
            UiAction::NewTerminalInSpace { command, template } => {
                let anchor = self
                    .projection
                    .active_space()
                    .and_then(|s| s.focused_pane.clone())
                    .map(|p| (p, Direction::Right));
                self.spawn_terminal_into_active_space(anchor, command, template, window, cx);
            }
            UiAction::SetSplitRatio { path, ratio } => {
                let mut next = self.doc.clone();
                if let Some(active) = next.active_space.clone()
                    && let Some(space) = next.space_mut(&active)
                    && space.active_layout_mut().set_ratio(&path, ratio).is_ok()
                {
                    self.doc = next.clone();
                    self.recompute_projection(window);
                    self.persist_doc(next, cx);
                }
            }
            UiAction::ToggleZoom(pane_opt) => {
                let target = pane_opt.or_else(|| {
                    self.projection
                        .active_space()
                        .and_then(|s| s.focused_pane.clone())
                });
                if let Some(pane) = target {
                    let mut next = self.doc.clone();
                    if let Some(active) = next.active_space.clone()
                        && let Some(space) = next.space_mut(&active)
                    {
                        let layout = space.active_layout_mut();
                        if layout.zoomed.as_deref() == Some(pane.as_str()) {
                            layout.unzoom();
                        } else {
                            let _ = layout.zoom(&pane);
                        }
                        self.doc = next.clone();
                        self.recompute_projection(window);
                        self.persist_doc(next, cx);
                    }
                }
            }
            UiAction::RenamePane { pane_id, title } => {
                if let Some(client) = self.client.clone() {
                    let mut labels = std::collections::HashMap::new();
                    labels.insert("title".to_owned(), title);
                    self.tokio.spawn(async move {
                        let _ = client.terminal_label(&pane_id, labels).await;
                    });
                }
            }
            UiAction::ClearPane(pane_id) => {
                if let Some(client) = self.client.clone() {
                    self.tokio.spawn(async move {
                        let _ = client.terminal_send(&pane_id, "\x0c", false, true).await;
                    });
                }
            }
            UiAction::OpenFind(pane_opt) => {
                let target = pane_opt.or_else(|| {
                    self.projection
                        .active_space()
                        .and_then(|s| s.focused_pane.clone())
                });
                if let Some(pane) = target
                    && let Some(tv) = self.panes.get(&pane)
                {
                    tv.update(cx, |v, cx| v.open_find(cx));
                }
            }
            UiAction::EnterCopyMode(pane_opt) => {
                let target = pane_opt.or_else(|| {
                    self.projection
                        .active_space()
                        .and_then(|s| s.focused_pane.clone())
                });
                if let Some(pane) = target
                    && let Some(tv) = self.panes.get(&pane)
                {
                    tv.update(cx, |v, cx| v.enter_copy_mode(cx));
                }
            }
            UiAction::RestartPane(pane_id) => {
                if let Some(client) = self.client.clone() {
                    let term = self.snapshot.terminal(&pane_id);
                    let cwd = term.map(|t| t.cwd.clone()).filter(|s| !s.is_empty());
                    let machine = term.and_then(|t| t.machine().map(str::to_owned));
                    let space_id = self.doc.space_of(&pane_id).map(|s| s.id.clone());
                    let rt = self.tokio.clone();
                    let stamp = self.identity.stamp();
                    cx.spawn(async move |this, cx| {
                        let res = rt
                            .spawn(async move {
                                client
                                    .terminal_run(&RunParams {
                                        cwd,
                                        on: machine,
                                        ..Default::default()
                                    })
                                    .await
                            })
                            .await;
                        if let Ok(Ok(rec)) = res {
                            let _ = this.update_in(cx, |win, window, cx| {
                                if win.identity.check(stamp).is_err() {
                                    return;
                                }
                                win.upsert_terminal_record(&rec);
                                win.panes.remove(&pane_id);
                                win.terminal_subs.remove(&pane_id);
                                win.attaching.remove(&pane_id);
                                let mut next = win.doc.clone();
                                if let Some(sid) = space_id.as_deref()
                                    && let Some(space) = next.space_mut(sid)
                                {
                                    let layout = space.active_layout_mut();
                                    let _ = layout.replace_pane(&pane_id, &rec.address);
                                    if !layout.contains(&rec.address) {
                                        if layout.is_empty() {
                                            *layout = Layout::single(rec.address.clone());
                                        } else if let Some(last) =
                                            layout.panes().last().map(|s| (*s).to_owned())
                                        {
                                            let _ =
                                                layout.split(&last, Direction::Right, &rec.address);
                                        }
                                    }
                                    next.active_space = Some(sid.to_owned());
                                    win.doc = next.clone();
                                    win.recompute_projection(window);
                                    win.reconcile_attachments(window, cx);
                                    win.persist_doc(next, cx);
                                }
                                cx.notify();
                            });
                        }
                    })
                    .detach();
                }
            }
            UiAction::CyclePane(next_dir) => {
                let mut next = self.doc.clone();
                if let Some(active) = next.active_space.clone()
                    && let Some(space) = next.space_mut(&active)
                    && space
                        .active_layout_mut()
                        .cycle_focus(if next_dir { 1 } else { -1 })
                {
                    self.doc = next.clone();
                    self.recompute_projection(window);
                    self.focus_active_terminal(window, cx);
                    self.persist_doc(next, cx);
                }
            }
            UiAction::SetSidebarWidth(w) => {
                self.sidebar_width = crate::sidebar::clamp_width(w);
            }
            UiAction::ToggleSidebar => {
                self.sidebar_open = !self.sidebar_open;
            }
            UiAction::ToggleSidebarFilter => {
                self.sidebar_filter_open = !self.sidebar_filter_open;
                if !self.sidebar_filter_open {
                    self.sidebar_filter_query.clear();
                }
            }
            UiAction::SetSidebarFilter(query) => {
                self.sidebar_filter_query = query;
            }
            UiAction::ToggleAgentsGrouped => {
                self.agents_grouped = !self.agents_grouped;
            }
            UiAction::CycleAgentFilter => {
                self.agent_filter = match self.agent_filter {
                    AgentFilter::All => AgentFilter::NeedsAttention,
                    AgentFilter::NeedsAttention => AgentFilter::Working,
                    AgentFilter::Working => AgentFilter::ThisWorkspace,
                    AgentFilter::ThisWorkspace => AgentFilter::All,
                };
            }
            UiAction::ToggleSidebarMenu => {
                self.sidebar_menu_open = !self.sidebar_menu_open;
                self.tab_menu_open = false;
            }
            UiAction::ToggleTabMenu => {
                self.tab_menu_open = !self.tab_menu_open;
                self.sidebar_menu_open = false;
            }
            UiAction::SetAgentFilter(filter) => {
                self.agent_filter = filter;
            }
            UiAction::SelectAgent(address) => {
                self.selected_agent = Some(address.clone());
                self.unread_panes.retain(|p| p != &address);
                if let Some(space) = self
                    .doc
                    .spaces()
                    .iter()
                    .find(|s| s.contains_terminal(&address))
                {
                    let sid = space.id.clone();
                    self.handle_ui_action(UiAction::SelectSpace(sid), window, cx);
                    self.handle_ui_action(UiAction::FocusPane(address), window, cx);
                } else if let Some(term) = self.snapshot.terminal(&address).cloned() {
                    let space_id = Uuid::new_v4().to_string();
                    let machine = term.machine().map(str::to_owned);
                    let title = derive_space_name("", &term.cwd, machine.as_deref())
                        .unwrap_or_else(|| term.display_title().to_owned());
                    let mut space = Space::new(&space_id, title);
                    space.push_tab(Tab::single(Uuid::new_v4().to_string(), "1", address));
                    space.machine = machine;
                    let mut next = self.doc.clone();
                    if next.push_space(space).is_ok() {
                        next.active_space = Some(space_id);
                        self.doc = next.clone();
                        self.recompute_projection(window);
                        self.reconcile_attachments(window, cx);
                        self.focus_active_terminal(window, cx);
                        self.persist_doc(next, cx);
                    }
                }
            }
            UiAction::ToggleMachineCollapsed(machine) => {
                if !self.collapsed_machines.remove(&machine) {
                    self.collapsed_machines.insert(machine);
                }
            }
            UiAction::ToggleZen => {
                self.zen_mode = !self.zen_mode;
                if self.zen_mode {
                    self.sidebar_open = false;
                    self.details_open = false;
                    self.changes_open = false;
                    self.reminders_open = false;
                }
            }
            UiAction::ToggleDetails => {
                self.details_open = !self.details_open;
            }
            UiAction::ToggleChanges => {
                self.changes_open = !self.changes_open;
                if self.changes_open {
                    self.refresh_changes(cx);
                }
            }
            UiAction::ToggleReminders => {
                self.reminders_open = !self.reminders_open;
            }
            UiAction::ToggleShortcutPanel => {
                self.shortcuts_open = !self.shortcuts_open;
                self.shortcuts_filter.clear();
                self.shortcuts_filtering = false;
                if self.shortcuts_open {
                    self.settings_open = false;
                } else {
                    self.focus_active_terminal(window, cx);
                }
            }
            UiAction::ToggleShortcutFilter => {
                if self.shortcuts_open {
                    self.shortcuts_filtering = !self.shortcuts_filtering;
                }
            }
            UiAction::ClearShortcutFilter => {
                self.shortcuts_filter.clear();
            }
            UiAction::OpenPalette => {
                self.palette_open = true;
                self.palette_query.clear();
                self.palette_selected = 0;
            }
            UiAction::ClosePalette => {
                self.palette_open = false;
                self.focus_active_terminal(window, cx);
            }
            UiAction::SetPaletteQuery(query) => {
                self.palette_query = query;
                self.palette_selected = 0;
            }
            UiAction::PaletteExecute(id) => {
                self.palette_open = false;
                self.execute_palette_command(&id, window, cx);
            }
            UiAction::OpenSettings(section) => {
                self.settings_open = true;
                self.settings_section = section;
                if let Some(client) = self.client.clone() {
                    self.refresh_runtime_metadata(client, cx);
                }
            }
            UiAction::CloseSettings => {
                self.settings_open = false;
                self.focus_active_terminal(window, cx);
            }
            UiAction::DismissToast => {
                self.toasts.dismiss();
                self.active_toast = None;
            }
            UiAction::OpenToastTarget => {
                if let Some(n) = self.toasts.open() {
                    self.active_toast = None;
                    if !n.space_id.is_empty() {
                        self.handle_ui_action(UiAction::SelectSpace(n.space_id), window, cx);
                    }
                    if !n.pane_id.is_empty() {
                        self.handle_ui_action(UiAction::FocusPane(n.pane_id), window, cx);
                    }
                }
            }
            UiAction::OpenAttention => {
                if let Some(agent) = self
                    .projection
                    .filtered_agents(AgentFilter::NeedsAttention)
                    .first()
                {
                    let addr = agent.address.clone();
                    self.handle_ui_action(UiAction::SelectAgent(addr), window, cx);
                } else {
                    self.reminders_open = true;
                }
            }
            UiAction::ClearUnread(addr) => {
                self.unread_panes.retain(|p| p != &addr);
                self.recompute_projection(window);
            }
            UiAction::OpenPaneContextMenu { pane_id, x, y } => {
                let is_zoomed = self
                    .projection
                    .active_space()
                    .and_then(|s| s.zoomed_pane.as_deref())
                    == Some(pane_id.as_str());
                let is_live = self.snapshot.is_live(&pane_id);
                self.context_menu = Some(ContextMenuKind::Pane {
                    pane_id,
                    is_zoomed,
                    is_live,
                    x,
                    y,
                });
            }
            UiAction::OpenSpaceContextMenu { space_id, x, y } => {
                let name = self
                    .doc
                    .space(&space_id)
                    .map(|s| s.name.clone())
                    .unwrap_or_default();
                self.context_menu = Some(ContextMenuKind::Space {
                    space_id,
                    name,
                    x,
                    y,
                });
            }
            UiAction::CloseContextMenu => {
                self.context_menu = None;
            }
            UiAction::RefreshChanges => self.refresh_changes(cx),
            UiAction::SelectDiffCommit(hash) => {
                self.changes_commit = hash;
                self.refresh_changes(cx);
            }
            UiAction::SelectDiffFile(path) => self.load_diff_for_file(path, cx),
            UiAction::SetDiffLayout(layout) => {
                self.changes_layout = layout;
                self.changes_search = self
                    .changes_diff
                    .as_ref()
                    .and_then(|diff| run_diff_search(diff, layout, &self.changes_query));
            }
            UiAction::SetDiffSearchQuery(query) => {
                self.changes_query = query.clone();
                self.changes_search = self
                    .changes_diff
                    .as_ref()
                    .and_then(|diff| run_diff_search(diff, self.changes_layout, &query));
            }
            UiAction::StepDiffSearch(_) => {
                // `changes.rs` maintains its own active search index inside window-keyed state.
            }
            UiAction::CloseChanges => {
                self.changes_open = false;
                self.focus_active_terminal(window, cx);
            }
            UiAction::RefreshDetails => self.sync_sidebar_collector(),
            UiAction::InterruptTerminal(addr) => {
                if let Some(client) = self.client.clone() {
                    self.tokio.spawn(async move {
                        let _ = client.terminal_interrupt(&addr, Some(1.0)).await;
                    });
                }
            }
            UiAction::KillTerminal(addr) => {
                if let Some(client) = self.client.clone() {
                    self.tokio.spawn(async move {
                        let _ = client.terminal_kill(&addr).await;
                    });
                }
            }
            UiAction::RemoveTerminal(addr) => {
                if let Some(client) = self.client.clone() {
                    self.tokio.spawn(async move {
                        let _ = client.terminal_rm(&addr).await;
                    });
                }
            }
            UiAction::CopyText(text) => {
                cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
            }
            UiAction::JumpToReminder(id) => {
                if let Some(rem) = self.reminders.iter_mut().find(|r| r.id == id) {
                    rem.unread = false;
                    let sid = rem.space_id.clone();
                    let pid = rem.pane_id.clone();
                    if !sid.is_empty() {
                        self.handle_ui_action(UiAction::SelectSpace(sid), window, cx);
                    }
                    if !pid.is_empty() {
                        self.handle_ui_action(UiAction::FocusPane(pid), window, cx);
                    }
                }
            }
            UiAction::DismissReminder(id) => {
                self.reminders.retain(|r| r.id != id);
            }
            UiAction::DismissAllReminders => {
                self.reminders.clear();
            }
            UiAction::SelectSettingsSection(section) => {
                self.settings_section = section;
            }
            UiAction::UpdateSettings(next_settings) => {
                let saved = self
                    .prefs
                    .update(|s| *s = next_settings.clone())
                    .unwrap_or(next_settings);
                self.settings = saved;
                self.refresh_theme(window, cx);
            }
            UiAction::ResetSettingsDefaults => {
                let defaults = Settings::default();
                self.handle_ui_action(UiAction::UpdateSettings(defaults), window, cx);
            }
            UiAction::RefreshCoreRuntime => {
                if let Some(client) = self.client.clone() {
                    self.refresh_runtime_metadata(client, cx);
                }
            }
            UiAction::ReconnectCore => {
                self.connection = ConnectionState::Connecting;
                (self.hooks.on_reconnect)();
            }
            UiAction::RestartCore => {
                if let Some(client) = self.client.clone() {
                    self.tokio.spawn(async move {
                        let _ = client.server_restart(None).await;
                    });
                }
            }
            UiAction::StopCore => {
                if let Some(client) = self.client.clone() {
                    self.tokio.spawn(async move {
                        let _ = client.server_stop().await;
                    });
                }
            }
            UiAction::RefreshTemplates | UiAction::RefreshMachines => {
                if let Some(client) = self.client.clone() {
                    self.refresh_runtime_metadata(client, cx);
                }
            }
            UiAction::LaunchTemplate { name, new_space } => {
                if new_space {
                    self.handle_ui_action(
                        UiAction::CreateWorkspace {
                            name: name.clone(),
                            cwd: self.active_repo_dir().unwrap_or_default(),
                            machine: None,
                            command: None,
                            template: Some(name),
                        },
                        window,
                        cx,
                    );
                } else {
                    self.handle_ui_action(
                        UiAction::NewTerminalInSpace {
                            command: None,
                            template: Some(name),
                        },
                        window,
                        cx,
                    );
                }
            }
            UiAction::SaveLayoutTemplate { name } => {
                if let Some(space) = self
                    .doc
                    .active_space
                    .as_deref()
                    .and_then(|id| self.doc.space(id))
                    && let Some(root) = &space.active_layout().root
                    && let Ok(val) = serde_json::to_value(root)
                {
                    let tpl = LayoutTemplate {
                        name: name.trim().to_owned(),
                        root: val,
                    };
                    if self.prefs.save_layout_template(tpl).is_ok() {
                        self.layout_templates = self.prefs.layout_templates();
                    }
                }
            }
            UiAction::ApplyLayoutTemplate(name) => {
                if let Some(tpl) = self
                    .layout_templates
                    .iter()
                    .find(|t| t.name == name)
                    .cloned()
                    && let Ok(node) = serde_json::from_value(tpl.root)
                {
                    let mut next = self.doc.clone();
                    if let Some(active) = next.active_space.clone()
                        && let Some(space) = next.space_mut(&active)
                    {
                        let layout = space.active_layout_mut();
                        layout.root = Some(node);
                        layout.normalize();
                        self.doc = next.clone();
                        self.recompute_projection(window);
                        self.persist_doc(next, cx);
                    }
                }
            }
            UiAction::DeleteLayoutTemplate(name) => {
                if self.prefs.delete_layout_template(&name).is_ok() {
                    self.layout_templates = self.prefs.layout_templates();
                }
            }
            UiAction::AddMachine {
                name,
                target,
                via,
                session,
            } => {
                if let Some(client) = self.client.clone() {
                    let rt = self.tokio.clone();
                    let (target_opt, via_opt) = if via {
                        (None, Some(target))
                    } else {
                        (Some(target), None)
                    };
                    cx.spawn(async move |this, cx| {
                        let _ = rt
                            .spawn(async move {
                                client
                                    .machine_add(
                                        target_opt.as_deref(),
                                        (!name.trim().is_empty()).then_some(name.as_str()),
                                        session.as_deref().filter(|s| !s.trim().is_empty()),
                                        via_opt.as_deref(),
                                        false,
                                    )
                                    .await
                            })
                            .await;
                        let _ = this.update(cx, |win, cx| {
                            if let Some(c) = win.client.clone() {
                                win.refresh_runtime_metadata(c, cx);
                            }
                        });
                    })
                    .detach();
                }
            }
            UiAction::ConnectMachine(name) => {
                if let Some(client) = self.client.clone() {
                    let rt = self.tokio.clone();
                    cx.spawn(async move |this, cx| {
                        let _ = rt
                            .spawn(async move { client.machine_connect(&name).await })
                            .await;
                        let _ = this.update(cx, |win, cx| {
                            if let Some(c) = win.client.clone() {
                                win.refresh_runtime_metadata(c, cx);
                            }
                        });
                    })
                    .detach();
                }
            }
            UiAction::RenameMachine { old_name, new_name } => {
                if let Some(client) = self.client.clone() {
                    let rt = self.tokio.clone();
                    cx.spawn(async move |this, cx| {
                        let _ = rt
                            .spawn(async move { client.machine_rename(&old_name, &new_name).await })
                            .await;
                        let _ = this.update(cx, |win, cx| {
                            if let Some(c) = win.client.clone() {
                                win.refresh_runtime_metadata(c, cx);
                            }
                        });
                    })
                    .detach();
                }
            }
            UiAction::RemoveMachine(name) => {
                if let Some(client) = self.client.clone() {
                    let rt = self.tokio.clone();
                    cx.spawn(async move |this, cx| {
                        let _ = rt
                            .spawn(async move { client.machine_rm(&name, false).await })
                            .await;
                        let _ = this.update(cx, |win, cx| {
                            if let Some(c) = win.client.clone() {
                                win.refresh_runtime_metadata(c, cx);
                            }
                        });
                    })
                    .detach();
                }
            }
            UiAction::CreateNetworkInvite { name: _, ephemeral } => {
                if let Some(client) = self.client.clone() {
                    let rt = self.tokio.clone();
                    cx.spawn(async move |this, cx| {
                        let _ = rt
                            .spawn(async move {
                                client
                                    .network_invite_create(false, ephemeral.then_some("1h"))
                                    .await
                            })
                            .await;
                        let _ = this.update(cx, |win, cx| {
                            if let Some(c) = win.client.clone() {
                                win.refresh_runtime_metadata(c, cx);
                            }
                        });
                    })
                    .detach();
                }
            }
            UiAction::CancelNetworkInvite(id) => {
                if let Some(client) = self.client.clone() {
                    let rt = self.tokio.clone();
                    cx.spawn(async move |this, cx| {
                        let _ = rt
                            .spawn(async move { client.network_invite_cancel(&id).await })
                            .await;
                        let _ = this.update(cx, |win, cx| {
                            if let Some(c) = win.client.clone() {
                                win.refresh_runtime_metadata(c, cx);
                            }
                        });
                    })
                    .detach();
                }
            }
            UiAction::LeaveNetwork => {
                if let Some(client) = self.client.clone() {
                    let rt = self.tokio.clone();
                    cx.spawn(async move |this, cx| {
                        let _ = rt.spawn(async move { client.network_leave().await }).await;
                        let _ = this.update(cx, |win, cx| {
                            if let Some(c) = win.client.clone() {
                                win.refresh_runtime_metadata(c, cx);
                            }
                        });
                    })
                    .detach();
                }
            }
            UiAction::StartHostedLogin { name } => {
                let Some(client) = self.client.clone() else {
                    self.dialog.busy = false;
                    self.dialog.error = Some("Not connected to Herdr.".into());
                    return;
                };
                let rt = self.tokio.clone();
                cx.spawn(async move |this, cx| {
                    let start_client = Arc::clone(&client);
                    let started = rt
                        .spawn(async move {
                            start_client
                                .network_login_start(
                                    None,
                                    (!name.is_empty()).then_some(name.as_str()),
                                )
                                .await
                        })
                        .await;
                    let started = match started {
                        Ok(Ok(started)) => started,
                        Ok(Err(err)) => {
                            let _ = this.update(cx, |win, cx| {
                                win.dialog.busy = false;
                                win.dialog.error = Some(format!("Hosted login failed: {err}"));
                                cx.notify();
                            });
                            return;
                        }
                        Err(_) => return,
                    };
                    let url = started.url.clone();
                    let info = format!(
                        "Open {}\nand enter code {}\nWaiting for approval…",
                        started.url, started.user_code
                    );
                    let _ = this.update(cx, |win, cx| {
                        if matches!(win.dialog.kind, Some(DialogKind::HostedLogin)) {
                            win.dialog.info = Some(info);
                            cx.open_url(&url);
                            cx.notify();
                        }
                    });
                    let waited = rt
                        .spawn(async move { client.network_login_wait().await })
                        .await;
                    match waited {
                        Ok(Ok(joined)) => {
                            let _ = this.update(cx, |win, cx| {
                                if matches!(win.dialog.kind, Some(DialogKind::HostedLogin)) {
                                    win.dialog = DialogState::default();
                                }
                                win.settings_status =
                                    Some(format!("Joined {} ({})", joined.name, joined.network_id));
                                if let Some(c) = win.client.clone() {
                                    win.refresh_runtime_metadata(c, cx);
                                }
                                cx.notify();
                            });
                        }
                        Ok(Err(err)) => {
                            let _ = this.update(cx, |win, cx| {
                                if matches!(win.dialog.kind, Some(DialogKind::HostedLogin)) {
                                    win.dialog.busy = false;
                                    win.dialog.info = None;
                                    win.dialog.error = Some(format!("Hosted login failed: {err}"));
                                    cx.notify();
                                }
                            });
                        }
                        Err(_) => {}
                    }
                })
                .detach();
            }
            UiAction::SetNetworkRelay { url } => {
                let Some(client) = self.client.clone() else {
                    self.dialog.busy = false;
                    self.dialog.error = Some("Not connected to Herdr.".into());
                    return;
                };
                let rt = self.tokio.clone();
                cx.spawn(async move |this, cx| {
                    let resolved = rt
                        .spawn(async move {
                            let relay = herdr_core_client::RelayEndpointView {
                                url: url.clone(),
                                qad_port: None,
                                ca_sha256: None,
                            };
                            client.network_relays(None, &[relay]).await
                        })
                        .await;
                    let _ = this.update(cx, |win, cx| {
                        match resolved {
                            Ok(Ok(result)) => {
                                if matches!(
                                    win.dialog.kind,
                                    Some(DialogKind::SetNetworkRelay { .. })
                                ) {
                                    win.dialog = DialogState::default();
                                }
                                win.settings_status = Some(format!(
                                    "Relay updated (revision {}, {} endpoints)",
                                    result.rev,
                                    result.relays.len()
                                ));
                                if let Some(c) = win.client.clone() {
                                    win.refresh_runtime_metadata(c, cx);
                                }
                            }
                            Ok(Err(err)) => {
                                win.dialog.busy = false;
                                win.dialog.error = Some(format!("Relay update failed: {err}"));
                            }
                            Err(_) => {
                                win.dialog.busy = false;
                                win.dialog.error = Some("Relay update failed.".into());
                            }
                        }
                        cx.notify();
                    });
                })
                .detach();
            }
            UiAction::SetMachineAccess {
                machine,
                admin,
                inbound,
                outbound,
                extend,
                no_expiry,
            } => {
                let Some(client) = self.client.clone() else {
                    self.dialog.busy = false;
                    self.dialog.error = Some("Not connected to Herdr.".into());
                    return;
                };
                let rt = self.tokio.clone();
                let options = herdr_core_client::MachineAccessOptions {
                    admin,
                    extend,
                    inbound,
                    outbound,
                    no_expiry,
                };
                cx.spawn(async move |this, cx| {
                    let result = rt
                        .spawn(async move { client.machine_access(&machine, options).await })
                        .await;
                    let _ = this.update(cx, |win, cx| {
                        match result {
                            Ok(Ok(access)) => {
                                if matches!(win.dialog.kind, Some(DialogKind::DeviceAccess { .. }))
                                {
                                    win.dialog = DialogState::default();
                                }
                                win.settings_status = Some(format!(
                                    "Updated access for {} (inbound {}, outbound {})",
                                    access.name, access.inbound, access.outbound
                                ));
                                if let Some(c) = win.client.clone() {
                                    win.refresh_runtime_metadata(c, cx);
                                }
                            }
                            Ok(Err(err)) => {
                                win.dialog.busy = false;
                                win.dialog.error = Some(format!("Access update failed: {err}"));
                            }
                            Err(_) => {
                                win.dialog.busy = false;
                                win.dialog.error = Some("Access update failed.".into());
                            }
                        }
                        cx.notify();
                    });
                })
                .detach();
            }
            UiAction::BlockMachine { machine, off } => {
                if let Some(client) = self.client.clone() {
                    let rt = self.tokio.clone();
                    cx.spawn(async move |this, cx| {
                        let result = rt
                            .spawn(async move { client.machine_block(&machine, off).await })
                            .await;
                        let _ = this.update(cx, |win, cx| {
                            match result {
                                Ok(Ok(result)) => {
                                    win.settings_status = Some(format!(
                                        "{} device {}",
                                        if result.blocked {
                                            "Blocked"
                                        } else {
                                            "Unblocked"
                                        },
                                        result.key.chars().take(12).collect::<String>()
                                    ));
                                    if let Some(c) = win.client.clone() {
                                        win.refresh_runtime_metadata(c, cx);
                                    }
                                }
                                Ok(Err(err)) => {
                                    win.settings_status =
                                        Some(format!("Device update failed: {err}"));
                                }
                                Err(_) => {
                                    win.settings_status = Some("Device update failed.".into());
                                }
                            }
                            cx.notify();
                        });
                    })
                    .detach();
                }
            }
            UiAction::SetTerminalKeep { address, keep } => {
                if let Some(client) = self.client.clone() {
                    let rt = self.tokio.clone();
                    cx.spawn(async move |this, cx| {
                        let result = rt
                            .spawn(async move { client.terminal_keep(&address, keep).await })
                            .await;
                        let _ = this.update(cx, |win, cx| {
                            if let Ok(Ok(rec)) = result {
                                win.upsert_terminal_record(&rec);
                                cx.notify();
                            }
                        });
                    })
                    .detach();
                }
            }
            UiAction::OpenDialog(kind) => {
                let (input, secondary_input) = match &kind {
                    DialogKind::RenameWorkspace { current_name, .. }
                    | DialogKind::RenameTab { current_name, .. } => {
                        (current_name.clone(), String::new())
                    }
                    DialogKind::RenamePane { current_title, .. } => {
                        (current_title.clone(), String::new())
                    }
                    DialogKind::SaveLayoutTemplate { suggested_name } => {
                        (suggested_name.clone(), String::new())
                    }
                    DialogKind::NewWorkspace { name, cwd, .. } => (name.clone(), cwd.clone()),
                    DialogKind::SetNetworkRelay { current } => (current.clone(), String::new()),
                    DialogKind::DeviceAccess {
                        inbound, outbound, ..
                    } => (inbound.clone(), outbound.clone()),
                    _ => (String::new(), String::new()),
                };
                let toggle = matches!(&kind, DialogKind::DeviceAccess { admin: true, .. });
                self.dialog = DialogState {
                    kind: Some(kind),
                    input,
                    secondary_input,
                    third_input: String::new(),
                    toggle,
                    selected_option: None,
                    error: None,
                    info: None,
                    busy: false,
                };
            }
            UiAction::CloseDialog => {
                let pending_login = matches!(self.dialog.kind, Some(DialogKind::HostedLogin));
                self.dialog = DialogState::default();
                if pending_login && let Some(client) = self.client.clone() {
                    let rt = self.tokio.clone();
                    drop(rt.spawn(async move {
                        let _ = client.network_login_cancel().await;
                    }));
                }
                self.focus_active_terminal(window, cx);
            }
            UiAction::UpdateDialogInput {
                primary,
                secondary,
                third,
                toggle,
                selected_option,
            } => {
                self.dialog.input = primary;
                self.dialog.secondary_input = secondary;
                self.dialog.third_input = third;
                self.dialog.toggle = toggle;
                self.dialog.selected_option = selected_option;
                self.dialog.error = None;
            }
            UiAction::SubmitDialog => {
                self.submit_dialog(window, cx);
            }
            UiAction::PlainRestartShell | UiAction::PlainOpenFullApp | UiAction::PlainClose => {}
        }
        cx.notify();
    }

    fn submit_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(kind) = self.dialog.kind.clone() else {
            return;
        };
        match kind {
            DialogKind::NewWorkspace {
                template: kind_template,
                ..
            } => {
                let name = self.dialog.input.clone();
                let cwd = self.dialog.secondary_input.clone();
                let cmd = (!self.dialog.third_input.trim().is_empty())
                    .then(|| self.dialog.third_input.clone());
                let (machine, template) = if self.dialog.toggle {
                    (self.dialog.selected_option.clone(), kind_template)
                } else {
                    (None, self.dialog.selected_option.clone().or(kind_template))
                };
                self.dialog.busy = true;
                self.handle_ui_action(
                    UiAction::CreateWorkspace {
                        name,
                        cwd,
                        machine,
                        command: cmd,
                        template,
                    },
                    window,
                    cx,
                );
            }
            DialogKind::RenameWorkspace { space_id, .. } => {
                let name = self.dialog.input.clone();
                self.dialog = DialogState::default();
                self.handle_ui_action(UiAction::RenameWorkspace { space_id, name }, window, cx);
            }
            DialogKind::RenameTab { tab_id, .. } => {
                let name = self.dialog.input.clone();
                self.dialog = DialogState::default();
                self.handle_ui_action(UiAction::RenameTab { tab_id, name }, window, cx);
            }
            DialogKind::RenamePane { pane_id, .. } => {
                let title = self.dialog.input.clone();
                self.dialog = DialogState::default();
                self.handle_ui_action(UiAction::RenamePane { pane_id, title }, window, cx);
            }
            DialogKind::SaveLayoutTemplate { .. } => {
                let name = self.dialog.input.clone();
                self.dialog = DialogState::default();
                self.handle_ui_action(UiAction::SaveLayoutTemplate { name }, window, cx);
            }
            DialogKind::ConfirmClosePane { pane_id, .. } => {
                self.dialog = DialogState::default();
                self.handle_ui_action(UiAction::ClosePane(pane_id), window, cx);
            }
            DialogKind::ConfirmCloseWorkspace { space_id, .. } => {
                self.dialog = DialogState::default();
                self.handle_ui_action(UiAction::DeleteWorkspace(space_id), window, cx);
            }
            DialogKind::AddMachine => {
                let name = self.dialog.input.clone();
                let target = self.dialog.secondary_input.clone();
                let via = self.dialog.toggle;
                let session = (!self.dialog.third_input.trim().is_empty())
                    .then(|| self.dialog.third_input.clone());
                self.dialog = DialogState::default();
                self.handle_ui_action(
                    UiAction::AddMachine {
                        name,
                        target,
                        via,
                        session,
                    },
                    window,
                    cx,
                );
            }
            DialogKind::CreateNetworkInvite => {
                let name = self.dialog.input.clone();
                let ephemeral = self.dialog.toggle;
                self.dialog = DialogState::default();
                self.handle_ui_action(
                    UiAction::CreateNetworkInvite { name, ephemeral },
                    window,
                    cx,
                );
            }
            DialogKind::HostedLogin => {
                let name = self.dialog.input.trim().to_owned();
                self.dialog.busy = true;
                self.dialog.error = None;
                self.handle_ui_action(UiAction::StartHostedLogin { name }, window, cx);
            }
            DialogKind::SetNetworkRelay { .. } => {
                let url = self.dialog.input.trim().to_owned();
                self.dialog.busy = true;
                self.dialog.error = None;
                self.handle_ui_action(UiAction::SetNetworkRelay { url }, window, cx);
            }
            DialogKind::DeviceAccess { machine, .. } => {
                let inbound = self.dialog.input.trim().to_owned();
                let outbound = self.dialog.secondary_input.trim().to_owned();
                let extend = self.dialog.third_input.trim().to_owned();
                let admin = self.dialog.toggle;
                self.dialog.busy = true;
                self.dialog.error = None;
                self.handle_ui_action(
                    UiAction::SetMachineAccess {
                        machine,
                        admin: Some(admin),
                        inbound: (!inbound.is_empty()).then_some(inbound),
                        outbound: (!outbound.is_empty()).then_some(outbound),
                        extend: (!extend.is_empty()).then_some(extend),
                        no_expiry: false,
                    },
                    window,
                    cx,
                );
            }
        }
    }

    fn spawn_terminal_into_active_space(
        &mut self,
        split_from: Option<(String, Direction)>,
        command: Option<String>,
        template: Option<String>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(client) = self.client.clone() else {
            return;
        };
        let Some(active_id) = self.doc.active_space.clone() else {
            return;
        };
        let space = self.doc.space(&active_id).cloned();
        let machine = space.as_ref().and_then(|s| s.machine.clone());
        let cwd = self.active_repo_dir();
        let (argv, line) = build_run_command(template.as_deref(), command.as_deref());
        let rt = self.tokio.clone();
        let stamp = self.identity.stamp();
        cx.spawn(async move |this, cx| {
            let res = rt
                .spawn(async move {
                    client
                        .terminal_run(&RunParams {
                            argv,
                            line,
                            cwd,
                            on: machine,
                            ..Default::default()
                        })
                        .await
                })
                .await;
            if let Ok(Ok(rec)) = res {
                let _ = this.update_in(cx, |win, window, cx| {
                    if win.identity.check(stamp).is_err() {
                        return;
                    }
                    win.upsert_terminal_record(&rec);
                    let mut next = win.doc.clone();
                    if let Some(space) = next.space_mut(&active_id) {
                        if space.tabs.is_empty() && space.layout.is_empty() {
                            space.push_tab(Tab::single(
                                Uuid::new_v4().to_string(),
                                "1",
                                rec.address,
                            ));
                        } else {
                            let layout = space.active_layout_mut();
                            if let Some((target_pane, dir)) = split_from {
                                if layout.is_empty() {
                                    *layout = Layout::single(rec.address);
                                } else {
                                    let _ = layout.split(&target_pane, dir, &rec.address);
                                }
                            } else if layout.is_empty() {
                                *layout = Layout::single(rec.address);
                            } else if let Some(last) =
                                layout.panes().last().map(|s| (*s).to_owned())
                            {
                                let _ = layout.split(&last, Direction::Right, &rec.address);
                            }
                        }
                        win.doc = next.clone();
                        win.recompute_projection(window);
                        win.reconcile_attachments(window, cx);
                        win.persist_doc(next, cx);
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn spawn_tab_in_active_space(&mut self, cx: &mut Context<Self>) {
        let Some(client) = self.client.clone() else {
            return;
        };
        let Some(active_id) = self.doc.active_space.clone() else {
            return;
        };
        let machine = self.doc.space(&active_id).and_then(|s| s.machine.clone());
        let cwd = self.active_repo_dir();
        let rt = self.tokio.clone();
        let stamp = self.identity.stamp();
        cx.spawn(async move |this, cx| {
            let res = rt
                .spawn(async move {
                    client
                        .terminal_run(&RunParams {
                            cwd,
                            on: machine,
                            ..Default::default()
                        })
                        .await
                })
                .await;
            if let Ok(Ok(rec)) = res {
                let _ = this.update_in(cx, |win, window, cx| {
                    if win.identity.check(stamp).is_err() {
                        return;
                    }
                    win.upsert_terminal_record(&rec);
                    let mut next = win.doc.clone();
                    if let Some(space) = next.space_mut(&active_id) {
                        space.push_tab(Tab::single(Uuid::new_v4().to_string(), "", rec.address));
                        win.doc = next.clone();
                        win.recompute_projection(window);
                        win.reconcile_attachments(window, cx);
                        win.focus_active_terminal(window, cx);
                        win.persist_doc(next, cx);
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn spawn_workspace_on_machine(&mut self, machine: Option<String>, cx: &mut Context<Self>) {
        let Some(client) = self.client.clone() else {
            return;
        };
        let cwd = if machine.is_none() {
            self.active_repo_dir()
                .or_else(|| std::env::var("HOME").ok().filter(|h| !h.trim().is_empty()))
        } else {
            None
        };
        let rt = self.tokio.clone();
        let stamp = self.identity.stamp();
        cx.spawn(async move |this, cx| {
            let res = rt
                .spawn(async move {
                    client
                        .terminal_run(&RunParams {
                            cwd,
                            on: machine.clone(),
                            ..Default::default()
                        })
                        .await
                        .map(|rec| (rec, machine))
                })
                .await;
            if let Ok(Ok((rec, machine))) = res {
                let _ = this.update_in(cx, |win, window, cx| {
                    if win.identity.check(stamp).is_err() {
                        return;
                    }
                    win.upsert_terminal_record(&rec);
                    let id = Uuid::new_v4().to_string();
                    let title = derive_space_name("", &rec.cwd, machine.as_deref())
                        .unwrap_or_else(|| "Workspace".into());
                    let mut space = Space::new(&id, title);
                    space.push_tab(Tab::single(Uuid::new_v4().to_string(), "1", rec.address));
                    space.machine = machine;
                    let mut next = win.doc.clone();
                    if next.push_space(space).is_ok() {
                        next.active_space = Some(id);
                        win.doc = next.clone();
                        win.recompute_projection(window);
                        win.reconcile_attachments(window, cx);
                        win.focus_active_terminal(window, cx);
                        win.persist_doc(next, cx);
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn execute_palette_command(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(space_id) = id.strip_prefix("space:") {
            self.handle_ui_action(UiAction::SelectSpace(space_id.to_owned()), window, cx);
            return;
        }
        match id {
            "new_workspace" => {
                self.handle_ui_action(UiAction::OpenNewWorkspaceDialog { ssh: false }, window, cx)
            }
            "new_ssh_workspace" => {
                self.handle_ui_action(UiAction::OpenNewWorkspaceDialog { ssh: true }, window, cx)
            }
            "new_terminal" => self.handle_ui_action(
                UiAction::NewTerminalInSpace {
                    command: None,
                    template: None,
                },
                window,
                cx,
            ),
            "split_right" => {
                if let Some(pane) = self
                    .projection
                    .active_space()
                    .and_then(|s| s.focused_pane.clone())
                {
                    self.handle_ui_action(
                        UiAction::SplitPane {
                            pane_id: pane,
                            direction: SplitDirection::Right,
                        },
                        window,
                        cx,
                    );
                }
            }
            "split_down" => {
                if let Some(pane) = self
                    .projection
                    .active_space()
                    .and_then(|s| s.focused_pane.clone())
                {
                    self.handle_ui_action(
                        UiAction::SplitPane {
                            pane_id: pane,
                            direction: SplitDirection::Down,
                        },
                        window,
                        cx,
                    );
                }
            }
            "toggle_zoom" => self.handle_ui_action(UiAction::ToggleZoom(None), window, cx),
            "toggle_sidebar" => self.handle_ui_action(UiAction::ToggleSidebar, window, cx),
            "toggle_details" => self.handle_ui_action(UiAction::ToggleDetails, window, cx),
            "toggle_changes" => self.handle_ui_action(UiAction::ToggleChanges, window, cx),
            "toggle_reminders" => self.handle_ui_action(UiAction::ToggleReminders, window, cx),
            "toggle_shortcuts" => self.handle_ui_action(UiAction::ToggleShortcutPanel, window, cx),
            "toggle_zen" => self.handle_ui_action(UiAction::ToggleZen, window, cx),
            "open_settings" => self.handle_ui_action(
                UiAction::OpenSettings(SettingsSection::Appearance),
                window,
                cx,
            ),
            "reconnect" => self.handle_ui_action(UiAction::ReconnectCore, window, cx),
            "open_plain" => (self.hooks.on_open_plain)(cx),
            _ => {}
        }
    }

    fn build_palette_items(&self) -> Vec<PaletteItem> {
        let keys = direct_keys_for_platform(if cfg!(target_os = "macos") {
            "macos"
        } else {
            "linux"
        });
        let shortcut = |k: &str| keys.get(k).copied().unwrap_or("").to_owned();
        let mut items = vec![
            PaletteItem {
                id: "new_workspace".into(),
                title: "New Workspace".into(),
                category: "Workspace".into(),
                subtitle: "Create a local workspace".into(),
                shortcut: String::new(),
                keywords: "create space".into(),
            },
            PaletteItem {
                id: "new_ssh_workspace".into(),
                title: "New SSH Workspace".into(),
                category: "Workspace".into(),
                subtitle: "Open workspace on a remote machine".into(),
                shortcut: String::new(),
                keywords: "remote ssh".into(),
            },
            PaletteItem {
                id: "new_terminal".into(),
                title: "New Terminal".into(),
                category: "Terminal".into(),
                subtitle: "Open another pane in active workspace".into(),
                shortcut: shortcut("new_tab"),
                keywords: "tab shell".into(),
            },
            PaletteItem {
                id: "split_right".into(),
                title: "Split Right".into(),
                category: "Pane".into(),
                subtitle: "Split focused pane horizontally".into(),
                shortcut: shortcut("split_vertical"),
                keywords: "vertical divide".into(),
            },
            PaletteItem {
                id: "split_down".into(),
                title: "Split Down".into(),
                category: "Pane".into(),
                subtitle: "Split focused pane vertically".into(),
                shortcut: shortcut("split_horizontal"),
                keywords: "horizontal divide".into(),
            },
            PaletteItem {
                id: "toggle_zoom".into(),
                title: "Toggle Zoom Pane".into(),
                category: "Pane".into(),
                subtitle: "Zoom or restore focused pane".into(),
                shortcut: String::new(),
                keywords: "fullscreen".into(),
            },
            PaletteItem {
                id: "toggle_sidebar".into(),
                title: "Toggle Sidebar".into(),
                category: "View".into(),
                subtitle: "Show or hide workspace list".into(),
                shortcut: shortcut("toggle_sidebar"),
                keywords: "panel".into(),
            },
            PaletteItem {
                id: "toggle_details".into(),
                title: "Toggle Details Inspector".into(),
                category: "View".into(),
                subtitle: "Show git, ports, and terminal info".into(),
                shortcut: String::new(),
                keywords: "inspector".into(),
            },
            PaletteItem {
                id: "toggle_changes".into(),
                title: "Toggle Changes & Git Diff".into(),
                category: "View".into(),
                subtitle: "Inspect working tree & recent commits".into(),
                shortcut: String::new(),
                keywords: "git diff".into(),
            },
            PaletteItem {
                id: "toggle_reminders".into(),
                title: "Toggle Reminders".into(),
                category: "View".into(),
                subtitle: "Review blocked and completed agents".into(),
                shortcut: String::new(),
                keywords: "attention".into(),
            },
            PaletteItem {
                id: "toggle_shortcuts".into(),
                title: "Toggle Shortcut Reference".into(),
                category: "View".into(),
                subtitle: "Show keyboard shortcuts".into(),
                shortcut: String::new(),
                keywords: "help keys".into(),
            },
            PaletteItem {
                id: "toggle_zen".into(),
                title: "Toggle Zen Mode".into(),
                category: "View".into(),
                subtitle: "Hide surrounding panels".into(),
                shortcut: shortcut("zen"),
                keywords: "focus".into(),
            },
            PaletteItem {
                id: "open_settings".into(),
                title: "Open Settings".into(),
                category: "App".into(),
                subtitle: "Themes, terminal, core runtime, machines".into(),
                shortcut: shortcut("settings"),
                keywords: "preferences".into(),
            },
            PaletteItem {
                id: "reconnect".into(),
                title: "Reconnect Core".into(),
                category: "Core".into(),
                subtitle: "Reconnect to local or remote hc core".into(),
                shortcut: String::new(),
                keywords: "daemon".into(),
            },
            PaletteItem {
                id: "open_plain".into(),
                title: "Open Plain Terminal Window".into(),
                category: "App".into(),
                subtitle: "Single-terminal window without sidebar".into(),
                shortcut: String::new(),
                keywords: "plain".into(),
            },
        ];
        for space in &self.projection.spaces {
            items.push(PaletteItem {
                id: format!("space:{}", space.id),
                title: format!("Switch to {}", space.name),
                category: "Switch Workspace".into(),
                subtitle: space
                    .machine
                    .as_deref()
                    .unwrap_or("Local machine")
                    .to_owned(),
                shortcut: String::new(),
                keywords: space.name.clone(),
            });
        }
        items
    }

    fn build_shortcut_entries(&self) -> Vec<ShortcutEntry> {
        let keys = direct_keys_for_platform(if cfg!(target_os = "macos") {
            "macos"
        } else {
            "linux"
        });
        let p = format_prefix_label(&self.prefix.bindings.prefix);
        vec![
            // Panes
            ShortcutEntry {
                label: "Split right".into(),
                shortcut: "{prefix}  v".into(),
                category: "Panes".into(),
            },
            ShortcutEntry {
                label: "Split down".into(),
                shortcut: "{prefix}  -".into(),
                category: "Panes".into(),
            },
            ShortcutEntry {
                label: "Move focus".into(),
                shortcut: "{prefix}  h / j / k / l".into(),
                category: "Panes".into(),
            },
            ShortcutEntry {
                label: "Swap pane".into(),
                shortcut: "{prefix}  ⇧H / ⇧J / ⇧K / ⇧L".into(),
                category: "Panes".into(),
            },
            ShortcutEntry {
                label: "Zoom focused pane".into(),
                shortcut: "{prefix}  z".into(),
                category: "Panes".into(),
            },
            ShortcutEntry {
                label: "Close pane".into(),
                shortcut: "{prefix}  x".into(),
                category: "Panes".into(),
            },
            ShortcutEntry {
                label: "Resize mode".into(),
                shortcut: "{prefix}  r  (h/j/k/l · Esc)".into(),
                category: "Panes".into(),
            },
            ShortcutEntry {
                label: "Copy mode".into(),
                shortcut: "{prefix}  [".into(),
                category: "Panes".into(),
            },
            ShortcutEntry {
                label: "Cycle pane".into(),
                shortcut: "{prefix}  Space".into(),
                category: "Panes".into(),
            },
            ShortcutEntry {
                label: "Rename pane".into(),
                shortcut: "{prefix}  ⇧P".into(),
                category: "Panes".into(),
            },
            // Tabs
            ShortcutEntry {
                label: "New tab".into(),
                shortcut: "{prefix}  c".into(),
                category: "Tabs".into(),
            },
            ShortcutEntry {
                label: "Next / previous tab".into(),
                shortcut: "{prefix}  n / p".into(),
                category: "Tabs".into(),
            },
            ShortcutEntry {
                label: "Jump to tab 1–9".into(),
                shortcut: "{prefix}  1..9".into(),
                category: "Tabs".into(),
            },
            ShortcutEntry {
                label: "Rename tab".into(),
                shortcut: "{prefix}  ⇧T".into(),
                category: "Tabs".into(),
            },
            ShortcutEntry {
                label: "Close tab".into(),
                shortcut: "{prefix}  ⇧X".into(),
                category: "Tabs".into(),
            },
            // Workspaces & Session
            ShortcutEntry {
                label: "Toggle sidebar".into(),
                shortcut: "{prefix}  b".into(),
                category: "Workspaces & Session".into(),
            },
            ShortcutEntry {
                label: "Workspace picker".into(),
                shortcut: "{prefix}  w".into(),
                category: "Workspaces & Session".into(),
            },
            ShortcutEntry {
                label: "Goto picker".into(),
                shortcut: "{prefix}  g".into(),
                category: "Workspaces & Session".into(),
            },
            ShortcutEntry {
                label: "New workspace".into(),
                shortcut: "{prefix}  ⇧N".into(),
                category: "Workspaces & Session".into(),
            },
            ShortcutEntry {
                label: "Rename workspace".into(),
                shortcut: "{prefix}  ⇧W".into(),
                category: "Workspaces & Session".into(),
            },
            ShortcutEntry {
                label: "Close workspace".into(),
                shortcut: "{prefix}  ⇧D".into(),
                category: "Workspaces & Session".into(),
            },
            ShortcutEntry {
                label: "Keybind help".into(),
                shortcut: "{prefix}  ?".into(),
                category: "Workspaces & Session".into(),
            },
            ShortcutEntry {
                label: "Settings".into(),
                shortcut: "{prefix}  s".into(),
                category: "Workspaces & Session".into(),
            },
            ShortcutEntry {
                label: "Open notification target".into(),
                shortcut: "{prefix}  o".into(),
                category: "Workspaces & Session".into(),
            },
            ShortcutEntry {
                label: "Detach (keep running)".into(),
                shortcut: "{prefix}  q".into(),
                category: "Workspaces & Session".into(),
            },
            ShortcutEntry {
                label: "Send literal prefix".into(),
                shortcut: format!("{p}  {p}"),
                category: "Workspaces & Session".into(),
            },
            // Copy Mode
            ShortcutEntry {
                label: "Move cursor".into(),
                shortcut: "h / j / k / l · w / b / e".into(),
                category: "Copy Mode".into(),
            },
            ShortcutEntry {
                label: "Half-page up / down".into(),
                shortcut: "Ctrl+U / Ctrl+D".into(),
                category: "Copy Mode".into(),
            },
            ShortcutEntry {
                label: "Search forward / back".into(),
                shortcut: "/ · ? · n / N".into(),
                category: "Copy Mode".into(),
            },
            ShortcutEntry {
                label: "Select & copy".into(),
                shortcut: "v / Space · y / Enter".into(),
                category: "Copy Mode".into(),
            },
            ShortcutEntry {
                label: "Exit copy mode".into(),
                shortcut: "q / Esc".into(),
                category: "Copy Mode".into(),
            },
            // Direct Shortcuts
            ShortcutEntry {
                label: "New Tab".into(),
                shortcut: keys.get("new_tab").copied().unwrap_or("").into(),
                category: "Direct Shortcuts".into(),
            },
            ShortcutEntry {
                label: "Close Pane".into(),
                shortcut: keys.get("close_pane").copied().unwrap_or("").into(),
                category: "Direct Shortcuts".into(),
            },
            ShortcutEntry {
                label: "Split Right".into(),
                shortcut: keys.get("split_vertical").copied().unwrap_or("").into(),
                category: "Direct Shortcuts".into(),
            },
            ShortcutEntry {
                label: "Split Down".into(),
                shortcut: keys.get("split_horizontal").copied().unwrap_or("").into(),
                category: "Direct Shortcuts".into(),
            },
            ShortcutEntry {
                label: "Find in Terminal".into(),
                shortcut: keys.get("find").copied().unwrap_or("").into(),
                category: "Direct Shortcuts".into(),
            },
            ShortcutEntry {
                label: "Toggle Sidebar".into(),
                shortcut: keys.get("toggle_sidebar").copied().unwrap_or("").into(),
                category: "Direct Shortcuts".into(),
            },
            ShortcutEntry {
                label: "Command Palette".into(),
                shortcut: keys.get("goto").copied().unwrap_or("").into(),
                category: "Direct Shortcuts".into(),
            },
            ShortcutEntry {
                label: "Jump to Attention".into(),
                shortcut: keys.get("attention").copied().unwrap_or("").into(),
                category: "Direct Shortcuts".into(),
            },
            ShortcutEntry {
                label: "Settings".into(),
                shortcut: keys.get("settings").copied().unwrap_or("").into(),
                category: "Direct Shortcuts".into(),
            },
        ]
    }

    fn handle_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.palette_open
            || self.dialog.kind.is_some()
            || self.settings_open
            || self.sidebar_filter_open
        {
            return;
        }
        let m = event.keystroke.modifiers;
        let key = event.keystroke.key.as_str();
        let ch = event.keystroke.key_char.as_deref();

        if self.shortcuts_open {
            if self.shortcuts_filtering {
                if m.platform {
                    return;
                }
                match key {
                    "escape" => {
                        if !self.shortcuts_filter.is_empty() {
                            self.shortcuts_filter.clear();
                        }
                        self.shortcuts_filtering = false;
                    }
                    "enter" | "return" => {
                        self.shortcuts_filtering = false;
                    }
                    "backspace" => {
                        self.shortcuts_filter.pop();
                    }
                    _ if m.control && !m.alt && key.eq_ignore_ascii_case("u") => {
                        self.shortcuts_filter.clear();
                    }
                    _ if !m.control && !m.alt => {
                        let candidate = ch.or_else(|| (key.chars().count() == 1).then_some(key));
                        if let Some(s) = candidate
                            && s.chars().count() == 1
                            && s.chars().next().is_some_and(|c| !c.is_control())
                        {
                            self.shortcuts_filter.push_str(s);
                        }
                    }
                    _ => {}
                }
                cx.stop_propagation();
                window.prevent_default();
                cx.notify();
                return;
            }
            if !self.prefix.awaiting && !self.prefix.resize {
                if !m.control && !m.platform && !m.alt && (key == "/" || ch == Some("/")) {
                    self.shortcuts_filtering = true;
                    cx.stop_propagation();
                    window.prevent_default();
                    cx.notify();
                    return;
                }
                if m.control && !m.platform && !m.alt && key.eq_ignore_ascii_case("u") {
                    self.shortcuts_filter.clear();
                    cx.stop_propagation();
                    window.prevent_default();
                    cx.notify();
                    return;
                }
                if !m.control
                    && !m.platform
                    && !m.alt
                    && key == "backspace"
                    && !self.shortcuts_filter.is_empty()
                {
                    self.shortcuts_filter.pop();
                    cx.stop_propagation();
                    window.prevent_default();
                    cx.notify();
                    return;
                }
                if key == "escape" {
                    if !self.shortcuts_filter.is_empty() {
                        self.shortcuts_filter.clear();
                    } else {
                        self.shortcuts_open = false;
                        self.focus_active_terminal(window, cx);
                    }
                    cx.stop_propagation();
                    window.prevent_default();
                    cx.notify();
                    return;
                }
                if !m.control && !m.platform && !m.alt && !m.shift && key.eq_ignore_ascii_case("q")
                {
                    self.shortcuts_open = false;
                    self.shortcuts_filter.clear();
                    self.shortcuts_filtering = false;
                    self.focus_active_terminal(window, cx);
                    cx.stop_propagation();
                    window.prevent_default();
                    cx.notify();
                    return;
                }
            }
        }

        let key_str = normalize_gpui_key_for_prefix(key, ch, m.control, m.alt, m.shift, m.platform);

        let composing = self
            .projection
            .active_space()
            .and_then(|s| s.focused_pane.as_ref())
            .and_then(|p| self.panes.get(p))
            .is_some_and(|tv| tv.read(cx).marked_text().is_some());

        let result = self.prefix.handle(&key_str, composing);
        if !result.consumed {
            return;
        }
        cx.stop_propagation();
        window.prevent_default();
        if !result.send.is_empty()
            && let Some(pane) = self
                .projection
                .active_space()
                .and_then(|s| s.focused_pane.clone())
            && let Some(client) = self.client.clone()
        {
            let bytes = if result.send == [2, 2] {
                vec![2]
            } else {
                result.send
            };
            let text = String::from_utf8_lossy(&bytes).into_owned();
            self.tokio.spawn(async move {
                let _ = client.terminal_send(&pane, &text, false, true).await;
            });
        }
        match result.action.as_str() {
            "zoom" => self.handle_ui_action(UiAction::ToggleZoom(None), window, cx),
            "copy_mode" => self.handle_ui_action(UiAction::EnterCopyMode(None), window, cx),
            "settings" => self.handle_ui_action(
                UiAction::OpenSettings(SettingsSection::Appearance),
                window,
                cx,
            ),
            "help" => self.handle_ui_action(UiAction::ToggleShortcutPanel, window, cx),
            "new_workspace" => {
                self.handle_ui_action(UiAction::OpenNewWorkspaceDialog { ssh: false }, window, cx)
            }
            "rename_workspace" => {
                if let Some(space) = self.projection.active_space().cloned() {
                    self.handle_ui_action(
                        UiAction::OpenDialog(DialogKind::RenameWorkspace {
                            space_id: space.id,
                            current_name: space.name,
                        }),
                        window,
                        cx,
                    );
                }
            }
            "close_workspace" => {
                if let Some(space) = self.projection.active_space().cloned() {
                    self.handle_ui_action(
                        UiAction::OpenDialog(DialogKind::ConfirmCloseWorkspace {
                            space_id: space.id,
                            name: space.name,
                            live_count: space.counts.live,
                        }),
                        window,
                        cx,
                    );
                }
            }
            "workspace_picker" => self.handle_ui_action(UiAction::OpenPalette, window, cx),
            "detach" => window.remove_window(),
            "split_vertical" => {
                if let Some(pane) = self
                    .projection
                    .active_space()
                    .and_then(|s| s.focused_pane.clone())
                {
                    self.handle_ui_action(
                        UiAction::SplitPane {
                            pane_id: pane,
                            direction: SplitDirection::Right,
                        },
                        window,
                        cx,
                    );
                }
            }
            "split_horizontal" => {
                if let Some(pane) = self
                    .projection
                    .active_space()
                    .and_then(|s| s.focused_pane.clone())
                {
                    self.handle_ui_action(
                        UiAction::SplitPane {
                            pane_id: pane,
                            direction: SplitDirection::Down,
                        },
                        window,
                        cx,
                    );
                }
            }
            "new_tab" => self.handle_ui_action(UiAction::NewTabInSpace, window, cx),
            "rename_tab" => {
                if let Some(space) = self.projection.active_space()
                    && let Some(tab) = space.tabs.iter().find(|t| t.is_active)
                {
                    self.handle_ui_action(
                        UiAction::OpenDialog(DialogKind::RenameTab {
                            tab_id: tab.id.clone(),
                            current_name: tab.name.clone(),
                        }),
                        window,
                        cx,
                    );
                }
            }
            "previous_tab" => self.handle_ui_action(UiAction::PreviousTab, window, cx),
            "next_tab" => self.handle_ui_action(UiAction::NextTab, window, cx),
            "close_tab" => {
                if let Some(space) = self.projection.active_space() {
                    if let Some(tab_id) = space.active_tab_id.clone() {
                        self.handle_ui_action(UiAction::CloseTab(tab_id), window, cx);
                    } else if let Some(pane) = space.focused_pane.clone() {
                        self.handle_ui_action(UiAction::ClosePane(pane), window, cx);
                    }
                }
            }
            "switch_tab" => {
                if let Some(tab_id) = self
                    .projection
                    .active_space()
                    .and_then(|s| s.tabs.get(result.index))
                    .map(|t| t.id.clone())
                {
                    self.handle_ui_action(UiAction::SelectTab(tab_id), window, cx);
                }
            }
            "focus_pane_left" => self.move_focus(Direction::Left, window, cx),
            "focus_pane_down" => self.move_focus(Direction::Down, window, cx),
            "focus_pane_up" => self.move_focus(Direction::Up, window, cx),
            "focus_pane_right" => self.move_focus(Direction::Right, window, cx),
            "swap_pane_left" => self.swap_focused_pane(Direction::Left, window, cx),
            "swap_pane_down" => self.swap_focused_pane(Direction::Down, window, cx),
            "swap_pane_up" => self.swap_focused_pane(Direction::Up, window, cx),
            "swap_pane_right" => self.swap_focused_pane(Direction::Right, window, cx),
            "toggle_sidebar" => self.handle_ui_action(UiAction::ToggleSidebar, window, cx),
            "resize_left" => self.resize_focused_pane(Direction::Left, window, cx),
            "resize_down" => self.resize_focused_pane(Direction::Down, window, cx),
            "resize_up" => self.resize_focused_pane(Direction::Up, window, cx),
            "resize_right" => self.resize_focused_pane(Direction::Right, window, cx),
            "resize_mode" => {}
            "rename_pane" => {
                if let Some(space) = self.projection.active_space()
                    && let Some(pane_id) = space.focused_pane.clone()
                {
                    let current_title = space
                        .panes
                        .iter()
                        .find(|p| p.address == pane_id)
                        .map_or_else(String::new, |p| p.title.clone());
                    self.handle_ui_action(
                        UiAction::OpenDialog(DialogKind::RenamePane {
                            pane_id,
                            current_title,
                        }),
                        window,
                        cx,
                    );
                }
            }
            "cycle_pane_next" => self.handle_ui_action(UiAction::CyclePane(true), window, cx),
            "open_notification_target" => {
                self.handle_ui_action(UiAction::OpenToastTarget, window, cx)
            }
            "goto" => self.handle_ui_action(UiAction::OpenPalette, window, cx),
            "close_pane" => {
                if let Some(pane) = self
                    .projection
                    .active_space()
                    .and_then(|s| s.focused_pane.clone())
                {
                    self.handle_ui_action(UiAction::ClosePane(pane), window, cx);
                }
            }
            _ => {}
        }
        cx.notify();
    }

    fn command_sink(&self, cx: &Context<Self>) -> UiCommandSink {
        let weak = cx.weak_entity();
        Arc::new(move |action, window, cx| {
            let _ = weak.update(cx, |win, cx| {
                win.handle_ui_action(action, window, cx);
            });
        })
    }

    fn move_focus(&mut self, dir: Direction, window: &mut Window, cx: &mut Context<Self>) {
        let mut next = self.doc.clone();
        if let Some(active) = next.active_space.clone()
            && let Some(space) = next.space_mut(&active)
            && space.active_layout_mut().focus_neighbor(dir)
        {
            self.doc = next.clone();
            self.recompute_projection(window);
            self.focus_active_terminal(window, cx);
            self.persist_doc(next, cx);
            cx.notify();
        }
    }

    fn swap_focused_pane(&mut self, dir: Direction, window: &mut Window, cx: &mut Context<Self>) {
        let mut next = self.doc.clone();
        if let Some(active) = next.active_space.clone()
            && let Some(space) = next.space_mut(&active)
            && space.active_layout_mut().swap_neighbor(dir)
        {
            self.doc = next.clone();
            self.recompute_projection(window);
            self.focus_active_terminal(window, cx);
            self.persist_doc(next, cx);
            cx.notify();
        }
    }

    fn resize_focused_pane(&mut self, dir: Direction, window: &mut Window, cx: &mut Context<Self>) {
        let Some(pane) = self
            .projection
            .active_space()
            .and_then(|s| s.focused_pane.clone())
        else {
            return;
        };
        let mut next = self.doc.clone();
        let Some(active) = next.active_space.clone() else {
            return;
        };
        let Some(space) = next.space_mut(&active) else {
            return;
        };
        let layout = space.active_layout_mut();
        let Some(root) = layout.root.as_ref() else {
            return;
        };
        let Ok(path) = root.split_for(&pane, dir) else {
            return;
        };
        let Some((_, ratio)) = root.split_at(&path) else {
            return;
        };
        let delta = match dir {
            Direction::Left | Direction::Up => -0.05,
            Direction::Right | Direction::Down => 0.05,
        };
        if layout.resize(&pane, dir, ratio + delta).is_ok() {
            self.doc = next.clone();
            self.recompute_projection(window);
            self.persist_doc(next, cx);
            cx.notify();
        }
    }

    fn step_focused_find(&mut self, newer: bool, cx: &mut Context<Self>) {
        if let Some(pane) = self
            .projection
            .active_space()
            .and_then(|s| s.focused_pane.clone())
            && let Some(tv) = self.panes.get(&pane)
        {
            tv.update(cx, |v, cx| v.find_step(newer, cx));
        }
    }
}

impl Focusable for MainWindow {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for MainWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let sink = self.command_sink(cx);
        let active_space = self.projection.active_space().cloned();
        let area = Rect::from_size(
            f64::from(self.pane_bounds.width).max(320.0),
            f64::from(self.pane_bounds.height).max(240.0),
        );
        let (pane_rects, splits, is_zoomed) = self
            .doc
            .active_space
            .as_deref()
            .and_then(|id| self.doc.space(id))
            .map(|space| {
                let layout = space.active_layout();
                let (rects, splits) = layout.geometry(area);
                (rects, splits, layout.is_zoomed())
            })
            .unwrap_or_default();

        let panes: Vec<PaneViewCard> = pane_rects
            .into_iter()
            .map(|pr| {
                let meta = active_space
                    .as_ref()
                    .and_then(|s| s.panes.iter().find(|p| p.address == pr.pane_id));
                let terminal = meta.and_then(|m| self.panes.get(&m.address)).cloned();
                PaneViewCard {
                    pane_id: pr.pane_id.clone(),
                    rect: pr,
                    title: meta.map_or_else(|| "Terminal".into(), |m| m.title.clone()),
                    agent_name: meta.and_then(|m| m.agent_name.clone()),
                    program_state: meta.and_then(|m| m.program_state.clone()),
                    status_kind: meta.and_then(|m| m.status_kind.clone()),
                    status_msg: meta.map_or_else(String::new, |m| m.status_msg.clone()),
                    cwd: meta.map_or_else(String::new, |m| m.cwd.clone()),
                    is_live: meta.is_some_and(|m| m.is_live),
                    is_focused: meta.is_some_and(|m| m.is_focused),
                    is_zoomed: meta.is_some_and(|m| m.is_zoomed),
                    unread: meta.is_some_and(|m| m.unread),
                    terminal,
                }
            })
            .collect();

        let single_pane = (panes.len() == 1 || is_zoomed)
            .then(|| {
                panes
                    .iter()
                    .find(|p| p.is_focused)
                    .or(panes.first())
                    .cloned()
            })
            .flatten();
        let sidebar_props = SidebarProps {
            theme: self.theme.clone(),
            width: self.sidebar_width,
            open: self.sidebar_open && !self.zen_mode,
            projection: self.projection.clone(),
            agent_filter: self.agent_filter,
            agents_grouped: self.agents_grouped,
            filter_open: self.sidebar_filter_open,
            filter_query: self.sidebar_filter_query.clone(),
            sidebar_menu_open: self.sidebar_menu_open,
            collapsed_machines: self.collapsed_machines.clone(),
            sidebar_info: self.sidebar_entries.clone(),
            machines: self.machines.clone(),
            selected_agent: self.selected_agent.clone(),
            connection: self.connection.clone(),
        };
        let tabbar_props = TabBarProps {
            theme: self.theme.clone(),
            projection: self.projection.clone(),
            sidebar_open: self.sidebar_open,
            changes_open: self.changes_open,
            details_open: self.details_open,
            reminders_open: self.reminders_open,
            prefix_awaiting: self.prefix.awaiting,
            resize_mode: self.prefix.resize,
            prefix_label: format_prefix_label(&self.prefix.bindings.prefix),
            single_pane,
            is_zoomed,
            tab_menu_open: self.tab_menu_open,
            zen_mode: self.zen_mode,
            show_workspace_tabs: !self.zen_mode,
        };
        let pane_grid_props = PaneGridProps {
            theme: self.theme.clone(),
            space_id: active_space.as_ref().map(|s| s.id.clone()),
            space_name: active_space
                .as_ref()
                .map_or_else(|| "Workspace".into(), |s| s.name.clone()),
            panes,
            splits,
            is_zoomed,
            resize_mode: self.prefix.resize,
            empty_message: matches!(self.connection, ConnectionState::Connected { .. })
                .then_some("No terminals in this workspace yet — click New Terminal to start.")
                .or(Some("Connecting to herdr-core (hc)..."))
                .map(str::to_owned),
        };
        let changes_props = ChangesProps {
            theme: self.theme.clone(),
            open: self.changes_open && !self.zen_mode,
            repo_dir: self.changes_repo.clone(),
            loading: self.changes_loading,
            error: self.changes_error.clone(),
            changes: self.changes_data.clone(),
            commits: self.changes_commits.clone(),
            selected_commit: self.changes_commit.clone(),
            selected_file: self.changes_file.clone(),
            layout: self.changes_layout,
            diff: self.changes_diff.clone(),
            highlighted: self.changes_highlighted.clone(),
            search_query: self.changes_query.clone(),
            search_results: self.changes_search.clone(),
        };
        let details_props = DetailsProps {
            theme: self.theme.clone(),
            open: self.details_open && !self.zen_mode,
            snapshot: self.snapshot.clone(),
            active_space_id: self.projection.active_space_id.clone(),
            focused_pane: active_space.as_ref().and_then(|s| s.focused_pane.clone()),
            sidebar_entry: self
                .projection
                .active_space_id
                .as_ref()
                .and_then(|id| self.sidebar_entries.get(id))
                .cloned(),
            core_info: self.snapshot.core().cloned(),
        };
        let reminders_props = RemindersProps {
            theme: self.theme.clone(),
            open: self.reminders_open && !self.zen_mode,
            items: self.reminders.clone(),
        };
        let shortcuts_props = ShortcutPanelProps {
            theme: self.theme.clone(),
            open: self.shortcuts_open,
            prefix: self.prefix.bindings.prefix.clone(),
            filter: self.shortcuts_filter.clone(),
            filtering: self.shortcuts_filtering,
            entries: self.build_shortcut_entries(),
        };
        let palette_props = PaletteProps {
            theme: self.theme.clone(),
            open: self.palette_open,
            query: self.palette_query.clone(),
            items: self.build_palette_items(),
            selected: self.palette_selected,
        };
        let settings_props = SettingsProps {
            theme: self.theme.clone(),
            open: self.settings_open,
            section: self.settings_section,
            settings: self.settings.clone(),
            available_schemes: herdr_design::herdr_theme_names()
                .iter()
                .map(|s| (*s).to_owned())
                .collect(),
            core_runtime: self.core_runtime.clone(),
            templates: self.templates.clone(),
            layout_templates: self.layout_templates.clone(),
            machines: self.machines.clone(),
            network: self.network.clone(),
            busy: self.settings_busy,
            status_message: self.settings_status.clone(),
        };

        let weak_for_bounds = cx.weak_entity();
        let canvas_tracker = gpui::canvas(
            move |bounds: Bounds<Pixels>, _, cx| {
                let _ = weak_for_bounds.update(cx, |win, _| {
                    if bounds.size.width > px(100.0) && bounds.size.height > px(100.0) {
                        win.pane_bounds = bounds.size;
                    }
                });
            },
            |_, _, _, _| {},
        )
        .size_full()
        .absolute();

        let p = self.theme.palette;
        div()
            .id("herdr-main-window")
            .size_full()
            .flex()
            .flex_row()
            .relative()
            .bg(p.shell.to_hsla())
            .text_color(p.text.to_hsla())
            .track_focus(&self.focus)
            .capture_key_down(cx.listener(Self::handle_key_down))
            .on_action(cx.listener(|win, _: &NewWorkspace, w, cx| {
                win.handle_ui_action(UiAction::OpenNewWorkspaceDialog { ssh: false }, w, cx);
            }))
            .on_action(cx.listener(|win, _: &NewSshWorkspace, w, cx| {
                win.handle_ui_action(UiAction::OpenNewWorkspaceDialog { ssh: true }, w, cx);
            }))
            .on_action(cx.listener(|win, _: &NewTab, w, cx| {
                win.handle_ui_action(UiAction::NewTabInSpace, w, cx);
            }))
            .on_action(cx.listener(|win, _: &CloseTab, w, cx| {
                if let Some(space) = win.projection.active_space() {
                    if let Some(tab_id) = space.active_tab_id.clone() {
                        win.handle_ui_action(UiAction::CloseTab(tab_id), w, cx);
                    } else if let Some(pane) = space.focused_pane.clone() {
                        win.handle_ui_action(UiAction::ClosePane(pane), w, cx);
                    }
                }
            }))
            .on_action(cx.listener(|win, _: &ClosePane, w, cx| {
                if let Some(pane) = win
                    .projection
                    .active_space()
                    .and_then(|s| s.focused_pane.clone())
                {
                    win.handle_ui_action(UiAction::ClosePane(pane), w, cx);
                }
            }))
            .on_action(cx.listener(|win, _: &CloseWorkspace, w, cx| {
                if let Some(space) = win.projection.active_space().cloned() {
                    win.handle_ui_action(
                        UiAction::OpenDialog(DialogKind::ConfirmCloseWorkspace {
                            space_id: space.id,
                            name: space.name,
                            live_count: space.counts.live,
                        }),
                        w,
                        cx,
                    );
                }
            }))
            .on_action(cx.listener(|win, _: &RenameWorkspace, w, cx| {
                if let Some(space) = win.projection.active_space().cloned() {
                    win.handle_ui_action(
                        UiAction::OpenDialog(DialogKind::RenameWorkspace {
                            space_id: space.id,
                            current_name: space.name,
                        }),
                        w,
                        cx,
                    );
                }
            }))
            .on_action(cx.listener(|win, _: &RenameTab, w, cx| {
                if let Some(space) = win.projection.active_space()
                    && let Some(tab) = space.tabs.iter().find(|t| t.is_active)
                {
                    win.handle_ui_action(
                        UiAction::OpenDialog(DialogKind::RenameTab {
                            tab_id: tab.id.clone(),
                            current_name: tab.name.clone(),
                        }),
                        w,
                        cx,
                    );
                }
            }))
            .on_action(cx.listener(|win, _: &RenamePane, w, cx| {
                if let Some(space) = win.projection.active_space()
                    && let Some(pane_id) = space.focused_pane.clone()
                {
                    let current_title = space
                        .panes
                        .iter()
                        .find(|p| p.address == pane_id)
                        .map_or_else(String::new, |p| p.title.clone());
                    win.handle_ui_action(
                        UiAction::OpenDialog(DialogKind::RenamePane {
                            pane_id,
                            current_title,
                        }),
                        w,
                        cx,
                    );
                }
            }))
            .on_action(cx.listener(|win, _: &SaveLayoutTemplate, w, cx| {
                let suggested = win
                    .projection
                    .active_space()
                    .map_or_else(|| "layout".into(), |s| s.name.clone());
                win.handle_ui_action(
                    UiAction::OpenDialog(DialogKind::SaveLayoutTemplate {
                        suggested_name: suggested,
                    }),
                    w,
                    cx,
                );
            }))
            .on_action(cx.listener(|win, _: &PreviousWorkspace, w, cx| {
                win.handle_ui_action(UiAction::PreviousSpace, w, cx);
            }))
            .on_action(cx.listener(|win, _: &NextWorkspace, w, cx| {
                win.handle_ui_action(UiAction::NextSpace, w, cx);
            }))
            .on_action(cx.listener(|win, _: &PreviousTab, w, cx| {
                win.handle_ui_action(UiAction::PreviousTab, w, cx);
            }))
            .on_action(cx.listener(|win, _: &NextTab, w, cx| {
                win.handle_ui_action(UiAction::NextTab, w, cx);
            }))
            .on_action(cx.listener(|win, _: &SplitVertical, w, cx| {
                if let Some(pane) = win
                    .projection
                    .active_space()
                    .and_then(|s| s.focused_pane.clone())
                {
                    win.handle_ui_action(
                        UiAction::SplitPane {
                            pane_id: pane,
                            direction: SplitDirection::Right,
                        },
                        w,
                        cx,
                    );
                }
            }))
            .on_action(cx.listener(|win, _: &SplitHorizontal, w, cx| {
                if let Some(pane) = win
                    .projection
                    .active_space()
                    .and_then(|s| s.focused_pane.clone())
                {
                    win.handle_ui_action(
                        UiAction::SplitPane {
                            pane_id: pane,
                            direction: SplitDirection::Down,
                        },
                        w,
                        cx,
                    );
                }
            }))
            .on_action(cx.listener(|win, _: &ToggleZoom, w, cx| {
                win.handle_ui_action(UiAction::ToggleZoom(None), w, cx);
            }))
            .on_action(cx.listener(|win, _: &CyclePanePrevious, w, cx| {
                win.handle_ui_action(UiAction::CyclePane(false), w, cx);
            }))
            .on_action(cx.listener(|win, _: &CyclePaneNext, w, cx| {
                win.handle_ui_action(UiAction::CyclePane(true), w, cx);
            }))
            .on_action(cx.listener(|win, _: &FocusPaneLeft, w, cx| {
                win.move_focus(Direction::Left, w, cx);
            }))
            .on_action(cx.listener(|win, _: &FocusPaneRight, w, cx| {
                win.move_focus(Direction::Right, w, cx);
            }))
            .on_action(cx.listener(|win, _: &FocusPaneUp, w, cx| {
                win.move_focus(Direction::Up, w, cx);
            }))
            .on_action(cx.listener(|win, _: &FocusPaneDown, w, cx| {
                win.move_focus(Direction::Down, w, cx);
            }))
            .on_action(cx.listener(|win, _: &ClearPane, w, cx| {
                if let Some(pane) = win
                    .projection
                    .active_space()
                    .and_then(|s| s.focused_pane.clone())
                {
                    win.handle_ui_action(UiAction::ClearPane(pane), w, cx);
                }
            }))
            .on_action(cx.listener(|win, _: &Find, w, cx| {
                win.handle_ui_action(UiAction::OpenFind(None), w, cx);
            }))
            .on_action(cx.listener(|win, _: &FindNext, _, cx| win.step_focused_find(false, cx)))
            .on_action(cx.listener(|win, _: &FindPrevious, _, cx| win.step_focused_find(true, cx)))
            .on_action(cx.listener(|win, _: &CopyMode, w, cx| {
                win.handle_ui_action(UiAction::EnterCopyMode(None), w, cx);
            }))
            .on_action(cx.listener(|win, _: &EnterResizeMode, _, cx| {
                win.prefix.resize = !win.prefix.resize;
                cx.notify();
            }))
            .on_action(cx.listener(|win, _: &CancelMode, w, cx| {
                win.prefix.reset();
                win.palette_open = false;
                win.shortcuts_open = false;
                win.shortcuts_filtering = false;
                win.shortcuts_filter.clear();
                win.dialog = DialogState::default();
                win.context_menu = None;
                win.sidebar_menu_open = false;
                win.tab_menu_open = false;
                win.sidebar_filter_open = false;
                win.sidebar_filter_query.clear();
                win.focus_active_terminal(w, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|win, _: &ToggleSidebar, w, cx| {
                win.handle_ui_action(UiAction::ToggleSidebar, w, cx);
            }))
            .on_action(cx.listener(|win, _: &ToggleDetails, w, cx| {
                win.handle_ui_action(UiAction::ToggleDetails, w, cx);
            }))
            .on_action(cx.listener(|win, _: &ToggleChanges, w, cx| {
                win.handle_ui_action(UiAction::ToggleChanges, w, cx);
            }))
            .on_action(cx.listener(|win, _: &ToggleReminders, w, cx| {
                win.handle_ui_action(UiAction::ToggleReminders, w, cx);
            }))
            .on_action(cx.listener(|win, _: &ToggleZenMode, w, cx| {
                win.handle_ui_action(UiAction::ToggleZen, w, cx);
            }))
            .on_action(cx.listener(|win, _: &ToggleShortcutPanel, w, cx| {
                win.handle_ui_action(UiAction::ToggleShortcutPanel, w, cx);
            }))
            .on_action(cx.listener(|win, _: &OpenCommandPalette, w, cx| {
                win.handle_ui_action(UiAction::OpenPalette, w, cx);
            }))
            .on_action(cx.listener(|win, _: &WorkspacePicker, w, cx| {
                win.handle_ui_action(UiAction::OpenPalette, w, cx);
            }))
            .on_action(cx.listener(|win, _: &OpenSettings, w, cx| {
                win.handle_ui_action(UiAction::OpenSettings(SettingsSection::Appearance), w, cx);
            }))
            .on_action(cx.listener(|win, _: &OpenAttention, w, cx| {
                win.handle_ui_action(UiAction::OpenAttention, w, cx);
            }))
            .on_action(cx.listener(|win, _: &ReconnectCore, w, cx| {
                win.handle_ui_action(UiAction::ReconnectCore, w, cx);
            }))
            .on_action(cx.listener(|win, _: &RestartCore, w, cx| {
                win.handle_ui_action(UiAction::RestartCore, w, cx);
            }))
            .on_action(cx.listener(|win, _: &OpenPlainWindow, _, cx| (win.hooks.on_open_plain)(cx)))
            .on_action(cx.listener(|win, _: &Quit, _, cx| (win.hooks.on_quit)(cx)))
            .child(crate::sidebar::render(&sidebar_props, &sink, window, cx))
            .child(
                div()
                    .flex_1()
                    .h_full()
                    .min_w_0()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .relative()
                    .bg(p.content.to_hsla())
                    .child(crate::tabbar::render(&tabbar_props, &sink, window, cx))
                    .when_some(
                        crate::chrome::connection_banner(&self.connection, &self.theme, &sink),
                        |d, banner| d.child(banner),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .relative()
                            .child(canvas_tracker)
                            .child(crate::panes::render(&pane_grid_props, &sink, window, cx)),
                    ),
            )
            .child(crate::changes::render(&changes_props, &sink, window, cx))
            .child(crate::details::render(&details_props, &sink, window, cx))
            .child(crate::reminders::render(
                &reminders_props,
                &sink,
                window,
                cx,
            ))
            .child(crate::shortcut_panel::render(
                &shortcuts_props,
                &sink,
                window,
                cx,
            ))
            .child(crate::settings::render(&settings_props, &sink, window, cx))
            .child(crate::palette::render(&palette_props, &sink, window, cx))
            .child(crate::dialogs::render(
                &self.dialog,
                &self.theme,
                &sink,
                window,
                cx,
            ))
            .child(crate::context_menus::render(
                self.context_menu.as_ref(),
                &self.theme,
                &sink,
                window,
                cx,
            ))
            .child(crate::tabbar::render_popover(&tabbar_props, &sink))
            .child(crate::sidebar::render_popover(&sidebar_props, &sink))
            .child(crate::toasts::render(
                self.active_toast.as_ref(),
                &self.theme,
                &sink,
                window,
                cx,
            ))
    }
}

/// Standalone single-terminal `--plain` GPUI window controller.
pub struct PlainWindow {
    tokio: TokioHandle,
    prefs: Arc<PrefsStore>,
    hooks: AppPlatformHooks,
    focus: FocusHandle,
    client: Option<Arc<CoreClient>>,
    connection: ConnectionState,
    address: Option<String>,
    title: String,
    cwd: String,
    is_live: bool,
    terminal: Option<Entity<TerminalView>>,
    theme: UiTheme,
    themes: HerdrThemes,
    settings: Settings,
    _appearance_sub: Subscription,
}

impl PlainWindow {
    pub fn new(config: PlainWindowConfig, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let settings = config.prefs.settings();
        let system_dark = matches!(
            window.appearance(),
            WindowAppearance::Dark | WindowAppearance::VibrantDark
        );
        let (themes, theme) = resolve_themes(&settings, system_dark, window.is_window_active());
        themes.sync_to(cx);
        let cwd = std::env::current_dir()
            .ok()
            .map(|p| p.display().to_string())
            .unwrap_or_default();
        window.set_window_title("Herdr Terminal (Plain)");

        let appearance_sub = cx.observe_window_appearance(window, |this, window, cx| {
            let system_dark = matches!(
                window.appearance(),
                WindowAppearance::Dark | WindowAppearance::VibrantDark
            );
            let (themes, theme) =
                resolve_themes(&this.settings, system_dark, window.is_window_active());
            themes.sync_to(cx);
            let colors = TerminalColors::from_herdr(if theme.is_dark {
                &themes.dark
            } else {
                &themes.light
            });
            if let Some(tv) = &this.terminal {
                tv.update(cx, |v, cx| {
                    v.set_settings(this.settings.clone(), colors, cx)
                });
            }
            this.themes = themes;
            this.theme = theme;
            cx.notify();
        });

        let _ = config.target;
        Self {
            tokio: config.tokio,
            prefs: config.prefs,
            hooks: config.hooks,
            focus: cx.focus_handle(),
            client: None,
            connection: ConnectionState::Connecting,
            address: None,
            title: "Shell".into(),
            cwd,
            is_live: false,
            terminal: None,
            theme,
            themes,
            settings,
            _appearance_sub: appearance_sub,
        }
    }

    pub fn apply_core_event(
        &mut self,
        event: WindowCoreEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            WindowCoreEvent::Connecting => {
                self.connection = ConnectionState::Connecting;
            }
            WindowCoreEvent::Connected {
                client, version, ..
            } => {
                self.client = Some(Arc::clone(&client));
                let hello = client.hello_info();
                self.connection = ConnectionState::Connected {
                    core: CoreInfo {
                        id: hello.core.id.clone(),
                        name: hello.core.name.clone(),
                    },
                    version,
                };
                if self.terminal.is_none() {
                    self.spawn_and_attach_shell(client, window, cx);
                }
            }
            WindowCoreEvent::Disconnected { reason, .. } => {
                self.client = None;
                self.is_live = false;
                self.connection = ConnectionState::Reconnecting { reason };
            }
            WindowCoreEvent::Subscription(_) => {}
        }
        cx.notify();
    }

    fn spawn_and_attach_shell(
        &mut self,
        client: Arc<CoreClient>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let view_client = Arc::clone(&client);
        let rt = self.tokio.clone();
        let cwd = (!self.cwd.is_empty()).then(|| self.cwd.clone());
        let settings = self.settings.clone();
        let colors = TerminalColors::from_herdr(if self.theme.is_dark {
            &self.themes.dark
        } else {
            &self.themes.light
        });
        cx.spawn(async move |this, cx| {
            let res = rt
                .spawn(async move {
                    let rec = client
                        .terminal_run(&RunParams {
                            cwd,
                            ..Default::default()
                        })
                        .await?;
                    let (_, stream) = client
                        .terminal_attach(&AttachParams {
                            terminal: rec.address.clone(),
                            cols: 80,
                            rows: 24,
                            history: 20_000,
                            observe: false,
                            resize_notifications: true,
                            size_control: true,
                            resumed: false,
                            display: None,
                            caller: None,
                        })
                        .await?;
                    Ok::<_, herdr_core_client::ClientError>((rec.address, rec.cwd, stream))
                })
                .await;
            if let Ok(Ok((address, cwd, stream))) = res {
                let _ = this.update_in(cx, |win, window, cx| {
                    let tv = cx.new(|cx| {
                        let mut view = TerminalView::new(stream, settings, colors, window, cx);
                        view.set_core_client(Arc::clone(&view_client));
                        if !cwd.is_empty() {
                            view.set_directory(
                                cwd.clone(),
                                std::env::var_os("HOME").map(Into::into),
                            );
                        }
                        view
                    });
                    tv.update(cx, |v, cx| v.focus(window, cx));
                    win.address = Some(address.clone());
                    win.cwd = cwd;
                    win.is_live = true;
                    win.terminal = Some(tv);
                    window.set_window_title(&format!("{address} — Herdr Terminal"));
                    cx.notify();
                });
            }
        })
        .detach();
    }
}

impl Focusable for PlainWindow {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for PlainWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let weak = cx.weak_entity();
        let sink: UiCommandSink = Arc::new(move |action, window, cx| {
            let _ = weak.update(cx, |win, cx| match action {
                UiAction::PlainRestartShell => {
                    if let Some(client) = win.client.clone() {
                        win.terminal = None;
                        win.spawn_and_attach_shell(client, window, cx);
                    }
                }
                UiAction::PlainOpenFullApp => (win.hooks.on_open_full)(cx),
                UiAction::PlainClose => window.remove_window(),
                _ => {}
            });
        });

        let props = PlainProps {
            theme: self.theme.clone(),
            title: self.title.clone(),
            cwd: self.cwd.clone(),
            is_live: self.is_live,
            connection: self.connection.clone(),
            terminal: self.terminal.clone(),
        };
        let _ = &self.prefs;
        div()
            .id("herdr-plain-window")
            .size_full()
            .track_focus(&self.focus)
            .child(crate::plain::render(&props, &sink, window, cx))
    }
}

fn split_to_direction(dir: SplitDirection) -> Direction {
    match dir {
        SplitDirection::Right => Direction::Right,
        SplitDirection::Down => Direction::Down,
    }
}

fn run_diff_search(diff: &Diff, layout: DiffLayout, query: &str) -> Option<SearchResults> {
    if query.is_empty() {
        return None;
    }
    let search = Search::new(
        query,
        SearchOptions {
            regex: false,
            case: SearchCase::Smart,
            changed_only: false,
        },
    )
    .ok()?;
    Some(match layout {
        DiffLayout::Unified => search.unified(&diff.unified),
        DiffLayout::Split => search.split(&diff.split),
    })
}

fn resolve_themes(settings: &Settings, system_dark: bool, active: bool) -> (HerdrThemes, UiTheme) {
    let dark = match settings.window_theme.as_str() {
        "light" => false,
        "dark" => true,
        _ => system_dark,
    };
    let config_path = dirs_config_toml();
    let themes = match settings.color_scheme.as_str() {
        "native" => HerdrThemes::native(false),
        scheme => herdr_themes(&config_path, scheme).unwrap_or_else(|_| HerdrThemes::native(false)),
    };
    let (palette, resolved_dark) = if settings.color_scheme == "native" {
        (window_colors(dark, false, !active), dark)
    } else if dark {
        (themes.dark.colors, themes.dark.theme.dark)
    } else {
        (themes.light.colors, themes.light.theme.dark)
    };
    let ui_theme = UiTheme {
        palette,
        shape: shapes(herdr_design::window_corner_radius()),
        is_dark: resolved_dark,
        window_active: active,
    };
    (themes, ui_theme)
}

fn dirs_config_toml() -> std::path::PathBuf {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(std::path::PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| Path::new(&h).join(".config")))
        .unwrap_or_default();
    base.join("herdr").join("config.toml")
}

fn convert_machine_view(mv: MachineView) -> MachineInfo {
    MachineInfo {
        name: mv.name,
        target: mv.target,
        id: mv.id,
        host: mv.host,
        version: mv.version,
        state: mv.state,
        temporary: mv.temporary,
        via: mv.via,
        network: mv.network,
        admin: mv.admin,
        expires_at: mv.expires_at,
        inbound: mv.inbound,
        outbound: mv.outbound,
        keeps_running_after_logout: mv.keeps_running_after_logout,
        key: mv.key,
        logout_linger_user: mv.logout_linger_user,
        session: mv.session,
        shadows_network: mv.shadows_network,
        since_ms: mv.since_ms,
        why: mv.why,
    }
}

fn build_run_command(
    template: Option<&str>,
    command: Option<&str>,
) -> (Vec<String>, Option<String>) {
    let tpl = template.map(str::trim).filter(|s| !s.is_empty());
    let cmd = command.map(str::trim).filter(|s| !s.is_empty());
    match (tpl, cmd) {
        (Some(t), Some(c)) => (vec![t.to_owned(), c.to_owned()], None),
        (Some(t), None) => (vec![t.to_owned()], None),
        (None, Some(c)) => (Vec::new(), Some(c.to_owned())),
        (None, None) => (Vec::new(), None),
    }
}

fn derive_space_name(explicit: &str, cwd: &str, machine: Option<&str>) -> Option<String> {
    let explicit = explicit.trim();
    if !explicit.is_empty() {
        return Some(explicit.to_owned());
    }
    let cwd = cwd.trim().trim_end_matches(['/', '\\']);
    if !cwd.is_empty()
        && let Some(base) = cwd.rsplit(['/', '\\']).next().filter(|s| !s.is_empty())
    {
        return Some(base.to_owned());
    }
    machine
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

fn normalize_gpui_key_for_prefix(
    key: &str,
    key_char: Option<&str>,
    ctrl: bool,
    alt: bool,
    shift: bool,
    cmd: bool,
) -> String {
    let lower = key.to_ascii_lowercase();
    let mapped = match lower.as_str() {
        "escape" => "esc",
        "return" => "enter",
        "minus" => "-",
        other => other,
    };
    let is_shifted_symbol = |s: &str| {
        matches!(
            s,
            "?" | "%"
                | "\""
                | "!"
                | "@"
                | "#"
                | "$"
                | "^"
                | "&"
                | "*"
                | "("
                | ")"
                | "_"
                | "+"
                | "{"
                | "}"
                | "|"
                | ":"
                | "<"
                | ">"
                | "~"
        )
    };
    if !ctrl && !alt && !cmd && shift {
        if let Some(ch) = key_char
            && is_shifted_symbol(ch)
        {
            return ch.to_owned();
        }
        if mapped == "/" {
            return "?".to_owned();
        }
    }
    let shifted_symbol = is_shifted_symbol(mapped);
    let mut parts = Vec::new();
    if ctrl {
        parts.push("ctrl");
    }
    if alt {
        parts.push("alt");
    }
    if shift && !shifted_symbol {
        parts.push("shift");
    }
    if cmd {
        parts.push("cmd");
    }
    parts.push(mapped);
    parts.join("+")
}

fn format_prefix_label(prefix: &str) -> String {
    prefix
        .split('+')
        .filter(|part| !part.is_empty())
        .map(|part| match part.to_ascii_lowercase().as_str() {
            "ctrl" | "control" => "Ctrl".to_owned(),
            "cmd" | "super" | "command" => "Cmd".to_owned(),
            "alt" | "option" => "Alt".to_owned(),
            "shift" => "Shift".to_owned(),
            other if other.len() == 1 => other.to_ascii_uppercase(),
            other => other.to_owned(),
        })
        .collect::<Vec<_>>()
        .join(" + ")
}

fn resolve_doc_for_write(
    base: &WorkspaceDoc,
    ours: &WorkspaceDoc,
    existing: Option<&Value>,
) -> WorkspaceDoc {
    let Some(val) = existing else {
        return ours.clone();
    };
    match WorkspaceDoc::decode(0, val) {
        Ok(DocLoad::Found { doc: theirs, .. }) => merge(base, ours, &theirs).0,
        Ok(DocLoad::Absent { .. }) | Err(_) => ours.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn two_space_doc_with_tabs() -> WorkspaceDoc {
        let mut doc = WorkspaceDoc::new();
        let mut s1 = Space::new("s1", "First");
        s1.push_tab(Tab::single("tab-1", "1", "t1"));
        s1.push_tab(Tab::single("tab-2", "2", "t2"));
        s1.select_tab("tab-1");
        doc.push_space(s1).unwrap();
        doc.push_space(Space::single("s2", "Second", "t3")).unwrap();
        doc.active_space = Some("s1".into());
        doc
    }

    #[test]
    fn resolve_doc_for_write_preserves_space_switch_against_base() {
        let base = two_space_doc_with_tabs();
        let mut ours = base.clone();
        ours.active_space = Some("s2".into());
        let resolved = resolve_doc_for_write(&base, &ours, Some(&base.to_value()));
        assert_eq!(resolved.active_space.as_deref(), Some("s2"));
    }

    #[test]
    fn resolve_doc_for_write_preserves_tab_switch_against_base() {
        let base = two_space_doc_with_tabs();
        let mut ours = base.clone();
        ours.space_mut("s1").unwrap().select_tab("tab-2");
        let resolved = resolve_doc_for_write(&base, &ours, Some(&base.to_value()));
        assert_eq!(
            resolved.space("s1").and_then(|s| s.active_tab.as_deref()),
            Some("tab-2")
        );
    }

    #[test]
    fn gpui_key_normalization_preserves_ctrl_b_prefix_chords() {
        let mut machine = PrefixMachine::default();
        let prefix = normalize_gpui_key_for_prefix("b", None, true, false, false, false);
        assert!(machine.handle(&prefix, false).consumed);
        assert!(machine.awaiting);

        // macOS GPUI sends key="/" + shift=true + key_char=Some("?") for `?`.
        let help_mac = normalize_gpui_key_for_prefix("/", Some("?"), false, false, true, false);
        assert_eq!(help_mac, "?");
        assert_eq!(machine.handle(&help_mac, false).action, "help");

        // Fallback when key_char is omitted with Shift+/.
        assert!(machine.handle(&prefix, false).consumed);
        let help_fallback = normalize_gpui_key_for_prefix("/", None, false, false, true, false);
        assert_eq!(machine.handle(&help_fallback, false).action, "help");

        // Official Herdr split chords: `Ctrl+B v` (split_vertical) and `Ctrl+B -` (split_horizontal).
        assert!(machine.handle(&prefix, false).consumed);
        let split_v = normalize_gpui_key_for_prefix("v", Some("v"), false, false, false, false);
        assert_eq!(machine.handle(&split_v, false).action, "split_vertical");

        assert!(machine.handle(&prefix, false).consumed);
        let split_h = normalize_gpui_key_for_prefix("-", Some("-"), false, false, false, false);
        assert_eq!(machine.handle(&split_h, false).action, "split_horizontal");

        // `Ctrl+B b` toggles sidebar.
        assert!(machine.handle(&prefix, false).consumed);
        let toggle_sidebar =
            normalize_gpui_key_for_prefix("b", Some("b"), false, false, false, false);
        assert_eq!(
            machine.handle(&toggle_sidebar, false).action,
            "toggle_sidebar"
        );

        // `Ctrl+B Shift+H/J/K/L` swaps panes.
        for (k, expected) in [
            ("h", "swap_pane_left"),
            ("j", "swap_pane_down"),
            ("k", "swap_pane_up"),
            ("l", "swap_pane_right"),
        ] {
            assert!(machine.handle(&prefix, false).consumed);
            let chord = normalize_gpui_key_for_prefix(
                k,
                Some(&k.to_ascii_uppercase()),
                false,
                false,
                true,
                false,
            );
            assert_eq!(machine.handle(&chord, false).action, expected);
        }

        // Ctrl+B % ("split_vertical") and Ctrl+B " ("split_horizontal").
        assert!(machine.handle(&prefix, false).consumed);
        let pct = normalize_gpui_key_for_prefix("5", Some("%"), false, false, true, false);
        assert_eq!(machine.handle(&pct, false).action, "split_vertical");

        assert!(machine.handle(&prefix, false).consumed);
        let quote = normalize_gpui_key_for_prefix("'", Some("\""), false, false, true, false);
        assert_eq!(machine.handle(&quote, false).action, "split_horizontal");

        // Ctrl+B 2 switches to tab index 1; Ctrl+B h moves focus left.
        assert!(machine.handle(&prefix, false).consumed);
        let tab2 = machine.handle(
            &normalize_gpui_key_for_prefix("2", Some("2"), false, false, false, false),
            false,
        );
        assert_eq!((tab2.action.as_str(), tab2.index), ("switch_tab", 1));

        assert!(machine.handle(&prefix, false).consumed);
        assert_eq!(
            machine
                .handle(
                    &normalize_gpui_key_for_prefix("h", Some("h"), false, false, false, false),
                    false,
                )
                .action,
            "focus_pane_left"
        );

        // Ctrl+B r enters resize mode, l resizes right, Escape exits resize mode.
        assert!(machine.handle(&prefix, false).consumed);
        assert_eq!(
            machine
                .handle(
                    &normalize_gpui_key_for_prefix("r", Some("r"), false, false, false, false),
                    false,
                )
                .action,
            "resize_mode"
        );
        assert!(machine.resize);
        assert_eq!(
            machine
                .handle(
                    &normalize_gpui_key_for_prefix("l", Some("l"), false, false, false, false),
                    false,
                )
                .action,
            "resize_right"
        );
        let esc = normalize_gpui_key_for_prefix("escape", None, false, false, false, false);
        assert!(machine.handle(&esc, false).consumed);
        assert!(!machine.resize);

        // Ctrl+B Ctrl+B passes through literal prefix bytes.
        assert!(machine.handle(&prefix, false).consumed);
        assert_eq!(machine.handle(&prefix, false).send, vec![2, 2]);
    }
}
