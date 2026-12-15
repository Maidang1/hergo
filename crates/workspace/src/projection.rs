//! Pure workspace, machine-group, and agent sidebar projection built from
//! [`WorkspaceDoc`] and [`TerminalSnapshot`].

use std::collections::BTreeMap;

use crate::doc::{Space, WorkspaceDoc, Worktree};
use crate::machine::{MachineInfo, MachineState};
use crate::snapshot::TerminalSnapshot;
use crate::status::{ProgramState, representative_state};
use crate::terminal::Terminal;

/// Filter tabs for the Agents sidebar section.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AgentFilter {
    #[default]
    All,
    NeedsAttention,
    Working,
    ThisWorkspace,
}

/// Summary counts computed across a space's panes or across the whole snapshot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct StatusCounts {
    pub live: usize,
    pub total: usize,
    pub working: usize,
    pub blocked: usize,
    pub error: usize,
    pub done: usize,
    pub attention: usize,
}

impl StatusCounts {
    fn record(&mut self, terminal: &Terminal) {
        self.total += 1;
        if terminal.is_live() {
            self.live += 1;
        }
        if let Some(state) = terminal.program_state() {
            match state {
                ProgramState::Working => self.working += 1,
                ProgramState::Blocked => {
                    self.blocked += 1;
                    self.attention += 1;
                }
                ProgramState::Error => {
                    self.error += 1;
                    self.attention += 1;
                }
                ProgramState::Done => self.done += 1,
                ProgramState::Idle | ProgramState::Other(_) => {}
            }
        }
    }
}

/// Projected view of a single terminal pane inside a space.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PaneProjection {
    pub address: String,
    pub title: String,
    pub agent_name: Option<String>,
    pub program_state: Option<ProgramState>,
    pub status_kind: Option<String>,
    pub status_msg: String,
    pub cwd: String,
    pub is_live: bool,
    pub is_focused: bool,
    pub is_zoomed: bool,
    pub needs_attention: bool,
    pub is_working: bool,
    pub unread: bool,
}

/// Projected view of one tab inside a workspace.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TabProjection {
    pub id: String,
    pub name: String,
    pub detail: Option<String>,
    pub is_active: bool,
    pub representative: Option<ProgramState>,
    pub pane_count: usize,
}

/// Projected view of one workspace / space.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpaceProjection {
    pub id: String,
    pub name: String,
    pub machine: Option<String>,
    pub worktree: Option<Worktree>,
    pub cwd: String,
    pub is_active: bool,
    pub active_tab_id: Option<String>,
    pub tabs: Vec<TabProjection>,
    pub focused_pane: Option<String>,
    pub zoomed_pane: Option<String>,
    pub panes: Vec<PaneProjection>,
    pub representative: Option<ProgramState>,
    pub counts: StatusCounts,
    pub unread: usize,
}

/// Worktree subgroup inside a machine group, keeping main checkout before linked worktrees.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepoGroup {
    pub label: String,
    pub repo_key: String,
    pub spaces: Vec<SpaceProjection>,
}

/// Machine group in the Spaces sidebar (`None` = this local machine).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MachineGroup {
    pub machine: Option<String>,
    pub title: String,
    pub state: Option<MachineState>,
    pub spaces: Vec<SpaceProjection>,
    pub repos: Vec<RepoGroup>,
}

/// Projected entry for the Agents list / Reminders drawer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentProjection {
    pub address: String,
    pub space_id: Option<String>,
    pub space_name: Option<String>,
    pub machine: Option<String>,
    pub title: String,
    pub agent_name: String,
    pub program_state: Option<ProgramState>,
    pub status_kind: Option<String>,
    pub status_msg: String,
    pub cwd: String,
    pub is_live: bool,
    pub unread: bool,
}

/// Complete pure UI projection of workspace doc + live core snapshot.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AppProjection {
    pub active_space_id: Option<String>,
    pub spaces: Vec<SpaceProjection>,
    pub machine_groups: Vec<MachineGroup>,
    pub agents: Vec<AgentProjection>,
    pub counts: StatusCounts,
    pub total_attention: usize,
}

impl AppProjection {
    /// Builds a clean sidebar & pane projection from the current doc, snapshot, and unread pane addresses.
    #[must_use]
    pub fn build(
        doc: &WorkspaceDoc,
        snapshot: &TerminalSnapshot,
        unread_addresses: &[String],
    ) -> Self {
        let local_label = snapshot
            .core()
            .map(|c| c.name.as_str())
            .filter(|name| !name.is_empty())
            .unwrap_or("This machine")
            .to_owned();

        let mut spaces = Vec::with_capacity(doc.spaces().len());
        let mut space_by_pane: BTreeMap<String, (String, String)> = BTreeMap::new();

        for space in doc.spaces() {
            let proj = project_space(
                space,
                doc.active_space.as_deref(),
                snapshot,
                unread_addresses,
            );
            for address in space.all_panes() {
                space_by_pane.insert(address.to_owned(), (proj.id.clone(), proj.name.clone()));
            }
            spaces.push(proj);
        }

        let machine_groups = group_by_machine(&local_label, snapshot.machines(), &spaces);

        let mut counts = StatusCounts::default();
        let mut agents = Vec::new();
        for terminal in snapshot.terminals() {
            counts.record(terminal);
            if let Some(agent_name) = terminal.agent_name() {
                let (space_id, space_name) = space_by_pane
                    .get(&terminal.address)
                    .map(|(id, name)| (Some(id.clone()), Some(name.clone())))
                    .unwrap_or((None, None));
                let status = terminal.status.as_ref();
                agents.push(AgentProjection {
                    address: terminal.address.clone(),
                    space_id,
                    space_name,
                    machine: terminal.machine().map(str::to_owned),
                    title: terminal.display_title().to_owned(),
                    agent_name,
                    program_state: terminal.program_state(),
                    status_kind: status.and_then(|s| s.kind.clone()),
                    status_msg: status.map(|s| s.msg.clone()).unwrap_or_default(),
                    cwd: terminal.cwd.clone(),
                    is_live: terminal.is_live(),
                    unread: unread_addresses.iter().any(|a| a == &terminal.address),
                });
            }
        }
        agents.sort_by(|a, b| {
            agent_sort_rank(a)
                .cmp(&agent_sort_rank(b))
                .then_with(|| a.address.cmp(&b.address))
        });

        let total_attention = counts.attention + unread_addresses.len();
        Self {
            active_space_id: doc.active_space.clone(),
            spaces,
            machine_groups,
            agents,
            counts,
            total_attention,
        }
    }

    #[must_use]
    pub fn active_space(&self) -> Option<&SpaceProjection> {
        let active = self.active_space_id.as_deref()?;
        self.spaces.iter().find(|s| s.id == active)
    }

    #[must_use]
    pub fn filtered_agents(&self, filter: AgentFilter) -> Vec<&AgentProjection> {
        self.agents
            .iter()
            .filter(|agent| match filter {
                AgentFilter::All => true,
                AgentFilter::NeedsAttention => {
                    agent.unread
                        || matches!(
                            agent.program_state,
                            Some(ProgramState::Blocked | ProgramState::Error)
                        )
                }
                AgentFilter::Working => agent.program_state == Some(ProgramState::Working),
                AgentFilter::ThisWorkspace => {
                    self.active_space_id.is_some() && agent.space_id == self.active_space_id
                }
            })
            .collect()
    }
}

fn path_basename(path: &str) -> Option<String> {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return None;
    }
    let stripped = trimmed.trim_end_matches(['/', '\\']);
    if stripped.is_empty() {
        return Some("/".to_owned());
    }
    stripped
        .rsplit(['/', '\\'])
        .next()
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

/// Resolves the active working directory of `space` from pinned worktree metadata
/// or live terminal snapshots (active pane focus -> active tab panes -> all panes -> fallback worktree).
#[must_use]
pub fn live_space_cwd(space: &Space, snapshot: &TerminalSnapshot) -> Option<String> {
    if let Some(wt) = &space.worktree
        && wt.is_pinned()
        && !wt.checkout_path.trim().is_empty()
    {
        return Some(wt.checkout_path.clone());
    }
    let active_layout = space.active_layout();
    for addr in active_layout
        .focus()
        .into_iter()
        .chain(active_layout.panes())
        .chain(space.all_panes())
    {
        if let Some(term) = snapshot.terminal(addr)
            && !term.cwd.trim().is_empty()
        {
            return Some(term.cwd.clone());
        }
    }
    space
        .worktree
        .as_ref()
        .map(|w| w.checkout_path.clone())
        .filter(|p| !p.trim().is_empty())
}

fn resolved_space_name(space: &Space, live_cwd: Option<&str>) -> String {
    let fallback = if space.name.trim().is_empty() {
        space.id.as_str()
    } else {
        space.name.as_str()
    };
    if space.custom_name {
        return fallback.to_owned();
    }
    if let Some(wt) = &space.worktree
        && !wt.checkout_path.trim().is_empty()
        && !space.name.trim().is_empty()
        && path_basename(&wt.checkout_path)
            .is_some_and(|base| !base.eq_ignore_ascii_case(space.name.trim()))
    {
        return space.name.clone();
    }
    if let Some(cwd) = live_cwd
        && let Some(base) = path_basename(cwd)
    {
        return base;
    }
    fallback.to_owned()
}

fn project_space(
    space: &Space,
    active_space: Option<&str>,
    snapshot: &TerminalSnapshot,
    unread_addresses: &[String],
) -> SpaceProjection {
    let live_cwd = live_space_cwd(space, snapshot);
    let display_name = resolved_space_name(space, live_cwd.as_deref());
    let active_layout = space.active_layout();
    let focused = active_layout.focus().map(str::to_owned);
    let zoomed = active_layout
        .zoomed
        .as_deref()
        .filter(|z| active_layout.contains(z))
        .map(str::to_owned);
    let mut panes = Vec::new();

    for address in active_layout.panes() {
        let term = snapshot.terminal(address);
        let is_unread = unread_addresses.iter().any(|a| a == address);
        if let Some(term) = term {
            let status = term.status.as_ref();
            panes.push(PaneProjection {
                address: address.to_owned(),
                title: term.display_title().to_owned(),
                agent_name: term.agent_name(),
                program_state: term.program_state(),
                status_kind: status.and_then(|s| s.kind.clone()),
                status_msg: status.map(|s| s.msg.clone()).unwrap_or_default(),
                cwd: term.cwd.clone(),
                is_live: term.is_live(),
                is_focused: focused.as_deref() == Some(address),
                is_zoomed: zoomed.as_deref() == Some(address),
                needs_attention: term.needs_attention(),
                is_working: term.is_working(),
                unread: is_unread,
            });
        } else {
            panes.push(PaneProjection {
                address: address.to_owned(),
                title: address.to_owned(),
                agent_name: None,
                program_state: None,
                status_kind: None,
                status_msg: String::new(),
                cwd: String::new(),
                is_live: false,
                is_focused: focused.as_deref() == Some(address),
                is_zoomed: zoomed.as_deref() == Some(address),
                needs_attention: false,
                is_working: false,
                unread: is_unread,
            });
        }
    }

    let mut states = Vec::new();
    let mut counts = StatusCounts::default();
    let mut unread = 0_usize;
    for address in space.all_panes() {
        if unread_addresses.iter().any(|a| a == address) {
            unread += 1;
        }
        if let Some(term) = snapshot.terminal(address) {
            counts.record(term);
            if let Some(state) = term.program_state() {
                states.push(state);
            }
        }
    }

    let active_tab_id = space
        .active_tab_ref()
        .map(|t| t.id.clone())
        .or_else(|| (!space.layout.is_empty()).then(|| space.id.clone()));
    let tabs = if !space.tabs.is_empty() {
        let active_id = active_tab_id.as_deref();
        space
            .tabs
            .iter()
            .enumerate()
            .map(|(idx, tab)| {
                let tab_states: Vec<ProgramState> = tab
                    .layout
                    .panes()
                    .into_iter()
                    .filter_map(|addr| snapshot.terminal(addr).and_then(Terminal::program_state))
                    .collect();
                let name = if tab.name.trim().is_empty() {
                    (idx + 1).to_string()
                } else {
                    tab.name.clone()
                };
                let primary_addr = tab
                    .layout
                    .focused
                    .as_deref()
                    .filter(|addr| tab.layout.contains(addr))
                    .or_else(|| tab.layout.panes().first().copied());
                let detail = primary_addr
                    .and_then(|addr| snapshot.terminal(addr))
                    .and_then(|term| tab_detail(term, &display_name));
                TabProjection {
                    id: tab.id.clone(),
                    name,
                    detail,
                    is_active: active_id == Some(tab.id.as_str()),
                    representative: representative_state(tab_states.iter()),
                    pane_count: tab.layout.pane_count(),
                }
            })
            .collect()
    } else if !space.layout.is_empty() {
        let primary_addr = space
            .layout
            .focused
            .as_deref()
            .filter(|addr| space.layout.contains(addr))
            .or_else(|| space.layout.panes().first().copied());
        let detail = primary_addr
            .and_then(|addr| snapshot.terminal(addr))
            .and_then(|term| tab_detail(term, &display_name));
        vec![TabProjection {
            id: space.id.clone(),
            name: "1".into(),
            detail,
            is_active: true,
            representative: representative_state(states.iter()),
            pane_count: space.layout.pane_count(),
        }]
    } else {
        Vec::new()
    };

    let representative = representative_state(states.iter());
    SpaceProjection {
        id: space.id.clone(),
        name: display_name,
        machine: space.machine.clone(),
        worktree: space.worktree.clone(),
        cwd: live_cwd.unwrap_or_default(),
        is_active: active_space == Some(space.id.as_str()),
        active_tab_id,
        tabs,
        focused_pane: focused,
        zoomed_pane: zoomed,
        panes,
        representative,
        counts,
        unread,
    }
}

fn group_by_machine(
    local_label: &str,
    machines: &[MachineInfo],
    spaces: &[SpaceProjection],
) -> Vec<MachineGroup> {
    let mut by_machine: BTreeMap<Option<String>, Vec<SpaceProjection>> = BTreeMap::new();
    for space in spaces {
        by_machine
            .entry(space.machine.clone())
            .or_default()
            .push(space.clone());
    }
    if by_machine.is_empty() {
        return Vec::new();
    }

    let mut groups = Vec::with_capacity(by_machine.len());
    if let Some(local_spaces) = by_machine.remove(&None) {
        groups.push(MachineGroup {
            machine: None,
            title: local_label.to_owned(),
            state: None,
            repos: group_by_repo(&local_spaces),
            spaces: local_spaces,
        });
    }
    for (machine_name, machine_spaces) in by_machine {
        let name = machine_name.clone().unwrap_or_default();
        let state = machines
            .iter()
            .find(|m| m.name == name)
            .map(|m| MachineState::parse(&m.state));
        groups.push(MachineGroup {
            machine: machine_name,
            title: name,
            state,
            repos: group_by_repo(&machine_spaces),
            spaces: machine_spaces,
        });
    }
    groups
}

fn group_by_repo(spaces: &[SpaceProjection]) -> Vec<RepoGroup> {
    let mut map: BTreeMap<String, Vec<SpaceProjection>> = BTreeMap::new();
    for space in spaces {
        let key = space
            .worktree
            .as_ref()
            .map(|wt| {
                if !wt.repo_key.is_empty() {
                    wt.repo_key.clone()
                } else if !wt.repo_root.is_empty() {
                    wt.repo_root.clone()
                } else {
                    wt.checkout_path.clone()
                }
            })
            .unwrap_or_default();
        map.entry(key).or_default().push(space.clone());
    }
    let mut repos: Vec<RepoGroup> = map
        .into_iter()
        .map(|(repo_key, mut group_spaces)| {
            // Keep main checkouts ahead of linked worktrees, matching legacy Go grouping.
            group_spaces.sort_by_key(|s| s.worktree.as_ref().is_some_and(|w| w.linked));
            let label = group_spaces
                .iter()
                .find_map(|s| s.worktree.as_ref())
                .map(|wt| {
                    let path = if !wt.repo_root.is_empty() {
                        &wt.repo_root
                    } else {
                        &wt.checkout_path
                    };
                    path.rsplit(['/', '\\'])
                        .find(|p| !p.is_empty())
                        .unwrap_or(path)
                        .to_owned()
                })
                .filter(|l| !l.is_empty())
                .unwrap_or_default();
            RepoGroup {
                label,
                repo_key,
                spaces: group_spaces,
            }
        })
        .collect();
    repos.sort_by_key(|r| r.repo_key.is_empty());
    repos
}

fn agent_sort_rank(agent: &AgentProjection) -> (u8, bool) {
    let rank = match &agent.program_state {
        Some(ProgramState::Blocked) => 0,
        Some(ProgramState::Error) => 1,
        Some(ProgramState::Working) => 2,
        Some(ProgramState::Done) => 3,
        Some(ProgramState::Idle) => 4,
        Some(ProgramState::Other(_)) => 5,
        None => 6,
    };
    (rank, !agent.is_live)
}

fn tab_detail(term: &Terminal, space_name: &str) -> Option<String> {
    if let Some(agent) = term.agent_name()
        && !agent.trim().is_empty()
    {
        return Some(agent);
    }
    if let Some(fg) = term
        .foreground
        .as_ref()
        .map(|fg| fg.name.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let proc_name = fg.rsplit(['/', '\\']).next().unwrap_or(fg).trim();
        let lower = proc_name.to_ascii_lowercase();
        if !proc_name.is_empty()
            && !matches!(
                lower.as_str(),
                "zsh" | "-zsh" | "bash" | "-bash" | "sh" | "fish" | "nu" | "login"
            )
        {
            return Some(proc_name.to_owned());
        }
    }
    let dir = term.cwd.trim().trim_end_matches(['/', '\\']);
    if let Some(base) = dir.rsplit(['/', '\\']).next().filter(|s| !s.is_empty())
        && !base.eq_ignore_ascii_case(space_name.trim())
    {
        return Some(base.to_owned());
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doc::Tab;
    use crate::layout::Layout;
    use crate::snapshot::snapshot_from_terminals;
    use crate::status::ProgramStatus;

    fn agent_terminal(address: &str, state: &str, app: &str) -> Terminal {
        let mut t = Terminal::live(address);
        t.status = Some(ProgramStatus {
            state: state.to_owned(),
            app: app.to_owned(),
            ..Default::default()
        });
        t.reported = true;
        t
    }

    #[test]
    fn builds_space_and_agent_projections_with_filters() {
        let mut doc = WorkspaceDoc::new();
        let mut s1 = Space::new("s1", "Backend").with_layout(Layout::single("t1"));
        s1.worktree = Some(Worktree::new("/work/repo"));
        let mut s2 = Space::new("s2", "Remote").with_layout(Layout::single("rohan/t2"));
        s2.machine = Some("rohan".into());
        doc.push_space(s1).unwrap();
        doc.push_space(s2).unwrap();
        doc.active_space = Some("s1".into());

        let snapshot = snapshot_from_terminals(vec![
            agent_terminal("t1", "working", "claude"),
            agent_terminal("rohan/t2", "blocked", "codex"),
        ])
        .unwrap();

        let proj = AppProjection::build(&doc, &snapshot, &["rohan/t2".into()]);
        assert_eq!(proj.spaces.len(), 2);
        assert_eq!(proj.machine_groups.len(), 2);
        assert_eq!(proj.machine_groups[0].machine, None);
        assert_eq!(proj.machine_groups[1].machine.as_deref(), Some("rohan"));
        assert_eq!(proj.counts.working, 1);
        assert_eq!(proj.counts.blocked, 1);
        assert_eq!(proj.filtered_agents(AgentFilter::NeedsAttention).len(), 1);
        assert_eq!(
            proj.filtered_agents(AgentFilter::NeedsAttention)[0].address,
            "rohan/t2"
        );
        assert_eq!(proj.filtered_agents(AgentFilter::ThisWorkspace).len(), 1);
        assert_eq!(
            proj.filtered_agents(AgentFilter::ThisWorkspace)[0].address,
            "t1"
        );
    }

    #[test]
    fn explicit_tabs_project_tab_strip_and_cross_tab_agents() {
        let mut s = Space::single("s1", "Work", "t1");
        s.push_tab(Tab::single("tb2", "2", "t2"));
        let mut doc = WorkspaceDoc::new();
        doc.push_space(s).unwrap();
        doc.active_space = Some("s1".into());

        let snapshot = snapshot_from_terminals(vec![
            agent_terminal("t1", "idle", "claude"),
            agent_terminal("t2", "working", "codex"),
        ])
        .unwrap();

        let proj = AppProjection::build(&doc, &snapshot, &[]);
        assert_eq!(proj.spaces[0].tabs.len(), 2);
        assert_eq!(proj.spaces[0].tabs[0].name, "1");
        assert_eq!(proj.spaces[0].tabs[0].detail.as_deref(), Some("claude"));
        assert!(!proj.spaces[0].tabs[0].is_active);
        assert_eq!(proj.spaces[0].tabs[1].name, "2");
        assert_eq!(proj.spaces[0].tabs[1].detail.as_deref(), Some("codex"));
        assert!(proj.spaces[0].tabs[1].is_active);
        assert_eq!(proj.spaces[0].panes.len(), 1);
        assert_eq!(proj.spaces[0].panes[0].address, "t2");
        assert_eq!(proj.spaces[0].counts.total, 2);
        assert_eq!(proj.spaces[0].counts.working, 1);
        assert_eq!(proj.agents[0].space_name.as_deref(), Some("Work"));
        assert_eq!(proj.agents[1].space_name.as_deref(), Some("Work"));
    }

    #[test]
    fn auto_named_space_tracks_live_cwd_across_cd() {
        let s_plain = Space::single("s1", "coze-loop-frontend", "t1");
        let mut s_legacy = Space::single("s2", "coze-loop-frontend", "t2");
        s_legacy.worktree = Some(Worktree::new("/work/coze-loop-frontend"));
        let mut doc = WorkspaceDoc::new();
        doc.push_space(s_plain).unwrap();
        doc.push_space(s_legacy).unwrap();
        doc.active_space = Some("s1".into());

        let mut t1 = agent_terminal("t1", "idle", "codex");
        t1.cwd = "/work/fornax_workspace".into();
        t1.reported = false;
        t1.status = None;
        let mut t2 = Terminal::live("t2");
        t2.cwd = "/work/fornax_workspace".into();

        let snapshot = snapshot_from_terminals(vec![t1, t2]).unwrap();
        let proj = AppProjection::build(&doc, &snapshot, &[]);
        assert_eq!(proj.spaces[0].name, "fornax_workspace");
        assert_eq!(proj.spaces[0].cwd, "/work/fornax_workspace");
        assert_eq!(proj.spaces[0].tabs[0].detail, None);
        assert_eq!(proj.spaces[1].name, "fornax_workspace");
        assert_eq!(proj.spaces[1].cwd, "/work/fornax_workspace");
    }

    #[test]
    fn agent_projection_inherits_updated_space_name_and_custom_name_stays_fixed() {
        let mut custom = Space::single("s1", "My Custom Space", "t1");
        custom.custom_name = true;
        let auto = Space::single("s2", "old-dir", "t2");
        let mut doc = WorkspaceDoc::new();
        doc.push_space(custom).unwrap();
        doc.push_space(auto).unwrap();

        let mut t1 = agent_terminal("t1", "working", "claude");
        t1.cwd = "/work/fornax_workspace".into();
        let mut t2 = agent_terminal("t2", "idle", "codex");
        t2.cwd = "/work/fornax_workspace".into();
        let snapshot = snapshot_from_terminals(vec![t1, t2]).unwrap();

        let proj = AppProjection::build(&doc, &snapshot, &[]);
        assert_eq!(proj.spaces[0].name, "My Custom Space");
        assert_eq!(proj.spaces[0].cwd, "/work/fornax_workspace");
        assert_eq!(proj.spaces[1].name, "fornax_workspace");
        assert_eq!(proj.spaces[1].cwd, "/work/fornax_workspace");
        assert!(
            proj.agents
                .iter()
                .any(|a| a.address == "t2" && a.space_name.as_deref() == Some("fornax_workspace"))
        );
    }

    #[test]
    fn legacy_manually_renamed_space_preserves_name_while_cwd_updates() {
        let mut legacy = Space::single("s1", "Frontend", "t1");
        legacy.worktree = Some(Worktree::new("/work/coze-loop-frontend"));
        let mut doc = WorkspaceDoc::new();
        doc.push_space(legacy).unwrap();

        let mut t1 = Terminal::live("t1");
        t1.cwd = "/work/fornax_workspace".into();
        let snapshot = snapshot_from_terminals(vec![t1]).unwrap();

        let proj = AppProjection::build(&doc, &snapshot, &[]);
        assert_eq!(proj.spaces[0].name, "Frontend");
        assert_eq!(proj.spaces[0].cwd, "/work/fornax_workspace");
    }
}
