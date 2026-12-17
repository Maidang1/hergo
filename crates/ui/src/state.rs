//! Shared GPUI actions, typed UI command sink, and read-only view-model props
//! bridging `MainWindow` state to modular views (`chrome`, `sidebar`, `panes`,
//! `panels`, `settings`, `plain`, `dialogs`).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use gpui::{App, Entity, Window, actions};
use herdr_core_client::{CoreConfig, HolderInfo, LoginSession, TemplateInfo};
use herdr_design::{Palette, Shape};
use herdr_git_diff::{Changes, Commit, Diff, Layout as DiffLayout, SearchResults};
use herdr_prefs::{LayoutTemplate, Settings};
use herdr_sidebar_info::Entry as SidebarInfoEntry;
use herdr_terminal_view::TerminalView;
use herdr_workspace::geometry::{PaneRect, SplitDirection, SplitRect};
use herdr_workspace::machine::{CoreInfo, MachineInfo};
use herdr_workspace::projection::{AgentFilter, AppProjection};
use herdr_workspace::snapshot::TerminalSnapshot;
use herdr_workspace::status::ProgramState;
use herdr_workspace::tree::TreePath;

actions!(
    herdr_ui,
    [
        NewWorkspace,
        NewSshWorkspace,
        RenameWorkspace,
        CloseWorkspace,
        PreviousWorkspace,
        NextWorkspace,
        WorkspacePicker,
        NewTab,
        RenameTab,
        CloseTab,
        PreviousTab,
        NextTab,
        SplitVertical,
        SplitHorizontal,
        ToggleZoom,
        ClosePane,
        FocusPaneLeft,
        FocusPaneRight,
        FocusPaneUp,
        FocusPaneDown,
        CyclePanePrevious,
        CyclePaneNext,
        RenamePane,
        ClearPane,
        Find,
        FindNext,
        FindPrevious,
        CopyMode,
        EnterResizeMode,
        CancelMode,
        ToggleSidebar,
        ToggleDetails,
        ToggleChanges,
        ToggleReminders,
        ToggleZenMode,
        ToggleShortcutPanel,
        OpenCommandPalette,
        OpenSettings,
        CheckForUpdates,
        SaveLayoutTemplate,
        OpenAttention,
        ReconnectCore,
        RestartCore,
        OpenPlainWindow,
        Quit,
    ]
);

/// Connection state between `herdr-ui` and the local or remote `hc` core daemon.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConnectionState {
    Connecting,
    Connected { core: CoreInfo, version: String },
    Reconnecting { reason: String },
    Offline { reason: String },
}

/// Visual tokens resolved for the active window & theme.
#[derive(Debug, Clone)]
pub struct UiTheme {
    pub palette: Palette,
    pub shape: Shape,
    pub is_dark: bool,
    pub window_active: bool,
}

impl Default for UiTheme {
    fn default() -> Self {
        Self {
            palette: herdr_design::window_colors(true, false, false),
            shape: herdr_design::shapes(10.0),
            is_dark: true,
            window_active: true,
        }
    }
}

/// Navigation sections in the Settings modal/sheet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SettingsSection {
    #[default]
    Appearance,
    Terminal,
    Notifications,
    CoreRuntime,
    Templates,
    Machines,
    About,
}

impl SettingsSection {
    pub const ALL: [Self; 7] = [
        Self::Appearance,
        Self::Terminal,
        Self::Notifications,
        Self::CoreRuntime,
        Self::Templates,
        Self::Machines,
        Self::About,
    ];

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Appearance => "Appearance",
            Self::Terminal => "Terminal",
            Self::Notifications => "Notifications",
            Self::CoreRuntime => "Core Runtime",
            Self::Templates => "Templates",
            Self::Machines => "Machines & Network",
            Self::About => "About & Updates",
        }
    }
}

/// Modal dialog payloads managed by [`dialogs`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DialogKind {
    NewWorkspace {
        name: String,
        cwd: String,
        machine: Option<String>,
        template: Option<String>,
        command: String,
    },
    RenameWorkspace {
        space_id: String,
        current_name: String,
    },
    RenameTab {
        tab_id: String,
        current_name: String,
    },
    RenamePane {
        pane_id: String,
        current_title: String,
    },
    SaveLayoutTemplate {
        suggested_name: String,
    },
    ConfirmClosePane {
        pane_id: String,
        agent: String,
    },
    ConfirmCloseWorkspace {
        space_id: String,
        name: String,
        live_count: usize,
    },
    AddMachine,
    CreateNetworkInvite,
    HostedLogin,
    SetNetworkRelay {
        current: String,
    },
    DeviceAccess {
        machine: String,
        name: String,
        inbound: String,
        outbound: String,
        admin: bool,
    },
    SpawnAgent {
        parent: Option<String>,
        template: Option<String>,
        machine: Option<String>,
        cwd: String,
    },
    SendToTerminal {
        address: String,
        is_blocked: bool,
        default_keys: bool,
    },
    WatchTerminal {
        address: String,
    },
    EditLabels {
        address: String,
    },
    EditHcTemplate {
        existing_name: Option<String>,
        name: String,
        description: String,
        command: String,
        body: String,
    },
    TerminalOutput {
        address: String,
        text: String,
        complete: bool,
        why: Option<String>,
    },
    NetworkInviteCreated {
        id: String,
        token: String,
        admin: bool,
        expires_at: u64,
        qr_svg: Option<String>,
        os_warning: Option<String>,
    },
    FileEditor {
        machine: Option<String>,
        path: String,
        cwd: Option<String>,
        content: String,
        lines: u64,
        loading: bool,
    },
    ApiSchema {
        version: String,
        method_count: usize,
        methods: Vec<String>,
        raw_json: String,
    },
}

/// Live dialog state held by the window controller.
#[derive(Debug, Clone, Default)]
pub struct DialogState {
    pub kind: Option<DialogKind>,
    pub input: String,
    pub secondary_input: String,
    pub third_input: String,
    pub toggle: bool,
    pub selected_option: Option<String>,
    pub extra: BTreeMap<String, String>,
    pub flags: BTreeMap<String, bool>,
    pub error: Option<String>,
    pub info: Option<String>,
    pub busy: bool,
}

/// Actions emitted by stateless view components to the window controller.
#[derive(Debug, Clone)]
pub enum UiAction {
    // Spaces / Workspaces
    SelectSpace(String),
    SelectTab(String),
    CloseTab(String),
    NewTabInSpace,
    PreviousTab,
    NextTab,
    CreateWorkspaceOnMachine(Option<String>),
    OpenNewWorkspaceDialog {
        ssh: bool,
    },
    CreateWorkspace {
        name: String,
        cwd: String,
        machine: Option<String>,
        command: Option<String>,
        template: Option<String>,
    },
    RenameWorkspace {
        space_id: String,
        name: String,
    },
    RenameTab {
        tab_id: String,
        name: String,
    },
    DeleteWorkspace(String),
    MoveWorkspace {
        space_id: String,
        delta: isize,
    },
    PreviousSpace,
    NextSpace,

    // Panes & Splits
    FocusPane(String),
    ClosePane(String),
    SplitPane {
        pane_id: String,
        direction: SplitDirection,
    },
    NewTerminalInSpace {
        command: Option<String>,
        template: Option<String>,
    },
    SetSplitRatio {
        path: TreePath,
        ratio: f64,
    },
    ToggleZoom(Option<String>),
    RenamePane {
        pane_id: String,
        title: String,
    },
    ClearPane(String),
    OpenFind(Option<String>),
    EnterCopyMode(Option<String>),
    RestartPane(String),
    CyclePane(bool),
    ToggleObservePane(String),
    ClaimSizeControl(String),
    ReadTerminalOutput {
        address: String,
        lines: usize,
    },
    EditScrollback(String),
    SendToTerminal {
        address: String,
        text: String,
        force: bool,
        wait: bool,
        if_status: Option<String>,
    },
    SendKeysToTerminal {
        address: String,
        keys: Vec<String>,
    },
    SpawnAgent {
        parent: Option<String>,
        name: Option<String>,
        cwd: String,
        machine: Option<String>,
        template: Option<String>,
        command: Option<String>,
        env: BTreeMap<String, String>,
        labels: BTreeMap<String, String>,
        keep: bool,
        rm: bool,
        outlive_parent: bool,
        no_notify: bool,
    },
    SetTerminalLabel {
        address: String,
        key: String,
        value: String,
    },
    RemoveTerminalLabel {
        address: String,
        key: String,
    },
    RemoveAllFinishedTerminals,
    ToggleFinishedExpanded,
    WatchTerminal {
        address: String,
        output: Option<String>,
        children: Option<String>,
        timeout_secs: Option<f64>,
    },
    CancelWatcher(String),

    // Sidebar & Agents
    SetSidebarWidth(f32),
    SetChangesWidth(f32),
    ToggleChangesFullscreen,
    ToggleSidebar,
    SetSidebarFilter(String),
    ToggleSidebarFilter,
    CycleAgentFilter,
    ToggleSidebarMenu,
    ToggleTabMenu,
    SetAgentFilter(AgentFilter),
    SelectAgent(String),
    ToggleAgentCollapsed(String),
    ToggleMachineCollapsed(String),

    // Chrome / Overlays / Panels
    ToggleZen,
    ToggleDetails,
    ToggleChanges,
    ToggleReminders,
    ToggleShortcutPanel,
    ToggleShortcutFilter,
    ClearShortcutFilter,
    OpenPalette,
    ClosePalette,
    SetPaletteQuery(String),
    PaletteExecute(String),
    OpenSettings(SettingsSection),
    CloseSettings,

    // Toasts & Attention
    DismissToast,
    OpenToastTarget,
    OpenAttention,
    ClearUnread(String),

    // Context menu
    OpenPaneContextMenu {
        pane_id: String,
        x: f32,
        y: f32,
    },
    OpenSpaceContextMenu {
        space_id: String,
        x: f32,
        y: f32,
    },
    CloseContextMenu,

    // Changes panel
    RefreshChanges,
    SelectDiffCommit(Option<String>),
    SelectDiffFile(String),
    SetDiffLayout(DiffLayout),
    SetDiffSearchQuery(String),
    StepDiffSearch(bool),
    CloseChanges,

    // Details panel
    RefreshDetails,
    InterruptTerminal(String),
    KillTerminal(String),
    RemoveTerminal(String),
    CopyText(String),

    // Reminders panel
    JumpToReminder(String),
    DismissReminder(String),
    DismissAllReminders,

    // Settings & Core/Machines/Templates
    SelectSettingsSection(SettingsSection),
    UpdateSettings(Settings),
    ResetSettingsDefaults,
    RefreshCoreRuntime,
    ReconnectCore,
    RestartCore,
    RestartCoreFresh,
    StopCore,
    UpdateCore,
    InspectApiSchema,
    SwitchCoreSession {
        session: String,
        socket: Option<String>,
    },
    SaveCoreConfig(CoreConfig),
    RefreshTemplates,
    LaunchTemplate {
        name: String,
        new_space: bool,
    },
    OpenEditHcTemplate(Option<String>),
    SaveHcTemplate {
        existing_name: Option<String>,
        name: String,
        description: String,
        command: String,
        body: String,
    },
    DeleteHcTemplate(String),
    SaveLayoutTemplate {
        name: String,
    },
    ApplyLayoutTemplate(String),
    DeleteLayoutTemplate(String),
    RefreshMachines,
    AddMachine {
        name: String,
        target: String,
        via: bool,
        session: Option<String>,
        temporary: bool,
    },
    ConnectMachine(String),
    RenameMachine {
        old_name: String,
        new_name: String,
    },
    RemoveMachine(String),
    RemoveMachineSshOnly(String),
    LoginMachine(String),
    UpdateMachineCore(String),
    PullRemoteDoc(String),
    PushRemoteDoc(String),
    CreateNetworkInvite {
        name: String,
        ephemeral: bool,
        admin: bool,
        hidden: bool,
        inbound: Option<String>,
        outbound: Option<String>,
        ttl: Option<String>,
    },
    CancelNetworkInvite(String),
    LeaveNetwork,
    StartHostedLogin {
        name: String,
        cloud_url: Option<String>,
    },
    CancelHostedLogin,
    SetNetworkRelay {
        url: String,
        claim_token: Option<String>,
        qad_port: Option<u16>,
        ca_sha256: Option<String>,
    },
    SetMachineAccess {
        machine: String,
        admin: Option<bool>,
        inbound: Option<String>,
        outbound: Option<String>,
        extend: Option<String>,
        no_expiry: bool,
    },
    BlockMachine {
        machine: String,
        off: bool,
    },
    SetTerminalKeep {
        address: String,
        keep: bool,
    },

    // File Viewer / Editor (`file.read`, `file.write`, `file.edit`)
    OpenFileEditor {
        machine: Option<String>,
        path: String,
        cwd: Option<String>,
    },
    SaveFileWrite {
        machine: Option<String>,
        path: String,
        cwd: Option<String>,
        content: String,
    },
    ApplyFileEdit {
        machine: Option<String>,
        path: String,
        cwd: Option<String>,
        old: String,
        new: String,
    },

    // Modals
    OpenDialog(DialogKind),
    CloseDialog,
    UpdateDialogInput {
        primary: String,
        secondary: String,
        third: String,
        toggle: bool,
        selected_option: Option<String>,
    },
    SetDialogExtra {
        key: String,
        value: String,
    },
    SetDialogFlag {
        key: String,
        value: bool,
    },
    SubmitDialog,

    // Plain window
    PlainRestartShell,
    PlainOpenFullApp,
    PlainClose,

    // App updates (GitHub Releases)
    CheckAppUpdates,
    DownloadAndInstallAppUpdate,
    CancelAppUpdate,
    RestartToApplyAppUpdate,
    OpenExternalUrl(String),
}

/// Metadata for a newer release discovered on GitHub Releases.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateReleaseInfo {
    pub version: String,
    pub tag_name: String,
    pub notes: Option<String>,
    pub release_url: String,
    pub asset_name: Option<String>,
    pub asset_size: Option<u64>,
    pub published_date: Option<String>,
    pub can_install: bool,
    pub install_unavailable_reason: Option<String>,
}

/// Observable lifecycle state of in-app update checking and installation.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum AppUpdateStatus {
    #[default]
    Idle,
    Checking,
    UpToDate,
    Available(UpdateReleaseInfo),
    Downloading {
        release: UpdateReleaseInfo,
        downloaded: u64,
        total: Option<u64>,
    },
    Installing {
        release: UpdateReleaseInfo,
    },
    ReadyToRestart {
        release: UpdateReleaseInfo,
        restart_path: Option<std::path::PathBuf>,
    },
    Error {
        message: String,
        release_url: Option<String>,
    },
}

/// Snapshot of GitHub update state shared across windows, sidebar, and Settings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppUpdateState {
    pub current_version: String,
    pub repo: String,
    pub status: AppUpdateStatus,
    pub last_checked_unix_secs: Option<u64>,
}

impl Default for AppUpdateState {
    fn default() -> Self {
        Self {
            current_version: env!("CARGO_PKG_VERSION").to_owned(),
            repo: "Maidang1/hergo".to_owned(),
            status: AppUpdateStatus::Idle,
            last_checked_unix_secs: None,
        }
    }
}

impl AppUpdateState {
    #[must_use]
    pub fn available_version(&self) -> Option<&str> {
        match &self.status {
            AppUpdateStatus::Available(release)
            | AppUpdateStatus::Downloading { release, .. }
            | AppUpdateStatus::Installing { release }
            | AppUpdateStatus::ReadyToRestart { release, .. } => Some(&release.version),
            AppUpdateStatus::Idle
            | AppUpdateStatus::Checking
            | AppUpdateStatus::UpToDate
            | AppUpdateStatus::Error { .. } => None,
        }
    }

    #[must_use]
    pub fn is_busy(&self) -> bool {
        matches!(
            self.status,
            AppUpdateStatus::Checking
                | AppUpdateStatus::Downloading { .. }
                | AppUpdateStatus::Installing { .. }
        )
    }

    #[must_use]
    pub fn release_url(&self) -> String {
        match &self.status {
            AppUpdateStatus::Available(release)
            | AppUpdateStatus::Downloading { release, .. }
            | AppUpdateStatus::Installing { release }
            | AppUpdateStatus::ReadyToRestart { release, .. } => release.release_url.clone(),
            AppUpdateStatus::Error {
                release_url: Some(url),
                ..
            } => url.clone(),
            AppUpdateStatus::Idle
            | AppUpdateStatus::Checking
            | AppUpdateStatus::UpToDate
            | AppUpdateStatus::Error {
                release_url: None, ..
            } => format!("https://github.com/{}/releases", self.repo),
        }
    }
}

/// Callback sink passed into view components so views stay decoupled from RPC & state storage.
pub type UiCommandSink = Arc<dyn Fn(UiAction, &mut Window, &mut App) + Send + Sync>;

/// Invokes a [`UiCommandSink`] with a typed [`UiAction`].
pub fn emit(sink: &UiCommandSink, action: UiAction, window: &mut Window, cx: &mut App) {
    sink(action, window, cx);
}

/// Active context menu target shown above windows.
#[derive(Debug, Clone, PartialEq)]
pub enum ContextMenuKind {
    Pane {
        pane_id: String,
        is_zoomed: bool,
        is_live: bool,
        x: f32,
        y: f32,
    },
    Space {
        space_id: String,
        name: String,
        x: f32,
        y: f32,
    },
}

/// Live toast displayed on top of content.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToastItem {
    pub title: String,
    pub body: String,
    pub kind_label: String,
    pub attention: bool,
    pub position: String,
    pub space_id: String,
    pub pane_id: String,
}

/// Props for the top titlebar & connection banner (`chrome.rs`).
#[derive(Debug, Clone)]
pub struct ChromeProps {
    pub theme: UiTheme,
    pub space_name: String,
    pub machine_name: Option<String>,
    pub live_count: usize,
    pub attention_count: usize,
    pub reminder_count: usize,
    pub sidebar_open: bool,
    pub details_open: bool,
    pub changes_open: bool,
    pub reminders_open: bool,
    pub shortcuts_open: bool,
    pub zen_mode: bool,
    pub prefix_awaiting: bool,
    pub resize_mode: bool,
    pub connection: ConnectionState,
}

/// Summary of a finished terminal shown in the sidebar's Finished section.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FinishedTerminalRow {
    pub address: String,
    pub title: String,
    pub machine: Option<String>,
    pub exit_code: Option<i32>,
    pub signal: Option<i32>,
    pub reason: Option<String>,
    pub finished_ms: Option<u64>,
}

/// Props for the collapsible sidebar (`sidebar.rs`).
#[derive(Debug, Clone)]
pub struct SidebarProps {
    pub theme: UiTheme,
    pub width: f32,
    pub open: bool,
    pub projection: Arc<AppProjection>,
    pub agent_filter: AgentFilter,
    pub filter_open: bool,
    pub filter_query: String,
    pub sidebar_menu_open: bool,
    pub collapsed_agents: BTreeSet<String>,
    pub collapsed_machines: BTreeSet<String>,
    pub sidebar_info: Arc<BTreeMap<String, SidebarInfoEntry>>,
    pub machines: Vec<MachineInfo>,
    pub selected_agent: Option<String>,
    pub connection: ConnectionState,
    pub finished_terminals: Vec<FinishedTerminalRow>,
    pub hidden_finished: u64,
    pub finished_expanded: bool,
    pub app_update: AppUpdateState,
}

/// Props for the top tab strip (`tabbar.rs`).
#[derive(Debug, Clone)]
pub struct TabBarProps {
    pub theme: UiTheme,
    pub projection: Arc<AppProjection>,
    pub sidebar_open: bool,
    pub changes_open: bool,
    pub details_open: bool,
    pub reminders_open: bool,
    pub prefix_awaiting: bool,
    pub resize_mode: bool,
    pub prefix_label: String,
    pub single_pane: Option<PaneViewCard>,
    pub is_zoomed: bool,
    pub tab_menu_open: bool,
    pub zen_mode: bool,
    pub show_workspace_tabs: bool,
}

/// One pane rendered inside [`PaneGridProps`].
#[derive(Debug, Clone)]
pub struct PaneViewCard {
    pub pane_id: String,
    pub rect: PaneRect,
    pub title: String,
    pub agent_name: Option<String>,
    pub program_state: Option<ProgramState>,
    pub status_kind: Option<String>,
    pub status_msg: String,
    pub progress: Option<u8>,
    pub turn: u64,
    pub first_message_error: Option<String>,
    pub keep: bool,
    pub cwd: String,
    pub is_live: bool,
    pub is_focused: bool,
    pub is_zoomed: bool,
    pub unread: bool,
    pub observing: bool,
    pub leads_size: bool,
    pub grid_cols: u16,
    pub grid_rows: u16,
    pub recovering_reason: Option<String>,
    pub finished_output: Option<String>,
    pub exit_summary: Option<String>,
    pub terminal: Option<Entity<TerminalView>>,
}

/// Props for the split-tree pane area (`panes.rs`).
#[derive(Debug, Clone)]
pub struct PaneGridProps {
    pub theme: UiTheme,
    pub space_id: Option<String>,
    pub space_name: String,
    pub panes: Vec<PaneViewCard>,
    pub splits: Vec<SplitRect>,
    pub is_zoomed: bool,
    pub resize_mode: bool,
    pub connecting: bool,
    pub empty_message: Option<String>,
}

/// One searchable command entry in the command palette (`palette.rs`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PaletteItem {
    pub id: String,
    pub title: String,
    pub category: String,
    pub subtitle: String,
    pub shortcut: String,
    pub keywords: String,
}

/// Props for the fuzzy command palette modal (`palette.rs`).
#[derive(Debug, Clone)]
pub struct PaletteProps {
    pub theme: UiTheme,
    pub open: bool,
    pub query: String,
    pub items: Vec<PaletteItem>,
    pub selected: usize,
}

/// Shortcut documentation entry rendered inside [`shortcut_panel`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShortcutEntry {
    pub label: String,
    pub shortcut: String,
    pub category: String,
}

/// Props for the 344px shortcut reference drawer (`shortcut_panel.rs`).
#[derive(Debug, Clone)]
pub struct ShortcutPanelProps {
    pub theme: UiTheme,
    pub open: bool,
    pub prefix: String,
    pub filter: String,
    pub filtering: bool,
    pub entries: Vec<ShortcutEntry>,
}

/// Props for the Git Changes & 100-commit history panel (`changes.rs`).
#[derive(Debug, Clone)]
pub struct ChangesProps {
    pub theme: UiTheme,
    pub open: bool,
    pub fullscreen: bool,
    pub width: f32,
    pub font_family: String,
    pub repo_machine: Option<String>,
    pub repo_dir: Option<String>,
    pub loading: bool,
    pub error: Option<String>,
    pub changes: Arc<Changes>,
    pub commits: Arc<Vec<Commit>>,
    pub selected_commit: Option<String>,
    pub selected_file: Option<String>,
    pub layout: DiffLayout,
    pub diff: Option<Arc<Diff>>,
    pub diff_loading: bool,
    pub generation: u64,
    pub search_query: String,
    pub search_results: Option<Arc<SearchResults>>,
}

/// Props for the workspace/pane inspector panel (`details.rs`).
#[derive(Debug, Clone)]
pub struct DetailsProps {
    pub theme: UiTheme,
    pub open: bool,
    pub snapshot: Arc<TerminalSnapshot>,
    pub active_space_id: Option<String>,
    pub focused_pane: Option<String>,
    pub sidebar_entry: Option<SidebarInfoEntry>,
    pub core_info: Option<CoreInfo>,
    pub watchers: Vec<crate::watchers::WatcherSummary>,
}

/// One queued or recent attention/done reminder (`reminders.rs`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReminderItem {
    pub id: String,
    pub pane_id: String,
    pub space_id: String,
    pub title: String,
    pub body: String,
    pub program_state: Option<ProgramState>,
    pub unread: bool,
}

/// Props for the Reminders drawer (`reminders.rs`).
#[derive(Debug, Clone)]
pub struct RemindersProps {
    pub theme: UiTheme,
    pub open: bool,
    pub items: Vec<ReminderItem>,
    pub watchers: Vec<crate::watchers::WatcherSummary>,
}

/// Live `hc` server runtime diagnostics shown in Settings -> Core Runtime.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CoreRuntimeInfo {
    pub connected: bool,
    pub core_id: String,
    pub core_name: String,
    pub version: String,
    pub pid: u32,
    pub session: String,
    pub socket_path: String,
    pub hc_binary: String,
    pub uptime_secs: u64,
    pub live_count: usize,
    pub finished_count: usize,
    pub terminal_count: usize,
    pub machine_count: usize,
    pub holders: Vec<HolderInfo>,
    pub installed_by: Option<String>,
    pub keeps_running_after_logout: Option<bool>,
    pub logout_linger_user: Option<String>,
    pub login_session: Option<LoginSession>,
    pub methods: Vec<String>,
    pub features: Vec<String>,
    pub core_config: CoreConfig,
    pub updating: bool,
    pub last_error: Option<String>,
}

impl CoreRuntimeInfo {
    #[must_use]
    pub fn supports(&self, method: &str) -> bool {
        self.methods.is_empty() || self.methods.iter().any(|m| m == method)
    }
}

/// Pending network join invite metadata shown in Settings -> Machines & Network.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NetworkInviteRow {
    pub id: String,
    pub admin: bool,
    pub inbound: String,
    pub outbound: String,
    pub expires_at_policy: Option<u64>,
    pub invite_expires_at: Option<u64>,
    pub joined: Option<String>,
}

/// One device in the Iroh network shown in Settings -> Machines & Network.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NetworkMemberRow {
    pub key: String,
    pub name: String,
    pub admin: bool,
    pub is_self: bool,
    pub blocked: bool,
    pub inbound: String,
    pub outbound: String,
    pub expires_at: Option<u64>,
}

/// Iroh mesh network status shown in Settings -> Machines & Network.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NetworkStatusInfo {
    pub enabled: bool,
    pub admin: bool,
    pub node_id: String,
    pub mode: Option<String>,
    pub cloud_url: Option<String>,
    pub fingerprint: Option<String>,
    pub relay_url: String,
    pub relay_state: String,
    pub sync_state: Option<String>,
    pub sync_error: Option<String>,
    pub equivocated: bool,
    pub ticket_exp: Option<u64>,
    pub relays: Vec<String>,
    pub shadowed: Vec<(String, String)>,
    pub invites: Vec<NetworkInviteRow>,
    pub members: Vec<NetworkMemberRow>,
}

/// Props for the Settings window/modal (`settings/`).
#[derive(Debug, Clone)]
pub struct SettingsProps {
    pub theme: UiTheme,
    pub open: bool,
    pub section: SettingsSection,
    pub settings: Settings,
    pub available_schemes: Vec<String>,
    pub core_runtime: CoreRuntimeInfo,
    pub templates: Vec<TemplateInfo>,
    pub layout_templates: Vec<LayoutTemplate>,
    pub machines: Vec<MachineInfo>,
    pub network: NetworkStatusInfo,
    pub busy: bool,
    pub status_message: Option<String>,
    pub app_update: AppUpdateState,
}

/// Props for single-terminal `--plain` mode (`plain.rs`).
#[derive(Debug, Clone)]
pub struct PlainProps {
    pub theme: UiTheme,
    pub title: String,
    pub cwd: String,
    pub is_live: bool,
    pub connection: ConnectionState,
    pub terminal: Option<Entity<TerminalView>>,
}
