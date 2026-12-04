package ui

import (
	"slices"
	"strings"

	"github.com/Maidang1/hergo/internal/app"
	"github.com/Maidang1/hergo/internal/design"
	"github.com/Maidang1/hergo/internal/herdr"
	"github.com/Maidang1/hergo/internal/icons"
	"github.com/Maidang1/hergo/internal/session"
	native "github.com/egoist/mygo/ui"
)

func machineName(machine herdr.Machine) string {
	if machine.ID == "" {
		return "This computer"
	}
	return fallback(machine.Label, machine.Target)
}

func (w *Window) remoteReady() bool {
	if w.machine.ID == "" {
		return true
	}
	v := w.currentView()
	return w.terminal != nil && v.State == session.Ready && !v.Stale &&
		(v.PaneID == "" || w.terminal.host.SurfaceReady(v.TabID, v.PaneID))
}

func (w *Window) remoteAction(action string) bool {
	if w.machine.ID == "" {
		return true
	}
	switch action {
	case "settings", "detach", "help", "toggle_sidebar", "zen",
		"goto", "workspace_picker", "attention", "previous_workspace", "next_workspace",
		"switch_workspace", "previous_tab", "next_tab", "switch_tab", "previous_agent",
		"next_agent", "focus_agent", "agent_view_next":
		return true
	case "new_workspace":
		return w.currentView().State == session.Ready && !w.currentView().Stale
	case "new_tab", "rename_tab", "rename_workspace", "close_tab", "close_pane",
		"split_vertical", "split_horizontal", "zoom", "rename_pane", "last_pane",
		"focus_pane_left", "focus_pane_right", "focus_pane_up", "focus_pane_down",
		"cycle_pane_next", "cycle_pane_previous", "clear_pane", "find", "find_next", "find_previous",
		"zoom_in", "zoom_out", "zoom_reset":
		return w.remoteReady()
	default:
		return false
	}
}

func (w *Window) ShowMachinesPage() {
	w.settings.page = slices.Index(settingsPages, "Machines")
	w.settings.machines.focusTarget = true
}

func (w *Window) SetWorkspaceMachine(machine herdr.Machine, model *app.App, retry func(herdr.Machine)) {
	w.CloseCommandSurface()
	w.closeChanges()
	w.findClose()
	if w.terminal != nil {
		w.terminal.host.Suspend()
		w.terminal.session.ObserveScroll("", "")
	}
	w.terminal = nil
	w.app, w.machine = model, machine
	w.projectionValid = false
	w.retry = func() { retry(w.machine) }
	w.machineGeneration++
	w.tabMenuOpen, w.sidebarMenuOpen = false, false
	w.details.open, w.details.busy = false, false
	w.details.generation++
	w.toasts = app.Toasts{}
	if w.controller != nil {
		w.controller.shortcut = shortcutState{}
		w.controller.message = ""
		w.controller.guardKnown, w.controller.guarded = false, false
	}
	w.BlurInput()
}

type workspaceGroup struct {
	machine herdr.Machine
	view    app.View
	rows    []app.WorkspaceRow
}

func (w *Window) workspaceGroups(active app.View) []workspaceGroup {
	machines := append([]herdr.Machine{{}}, w.settings.machines.catalog.Machines...)
	groups := make([]workspaceGroup, 0, len(machines))
	query := strings.TrimSpace(w.sidebarFilter)
	for _, machine := range machines {
		v := active
		if w.machine.ID != machine.ID {
			v = w.hooks.MachineView(machine.ID)
		}
		rows := v.Rows
		if query != "" && !strings.Contains(strings.ToLower(machineName(machine)), strings.ToLower(query)) {
			rows, _ = w.filteredSidebar(v)
			if len(rows) == 0 {
				continue
			}
		}
		groups = append(groups, workspaceGroup{machine: machine, view: v, rows: rows})
	}
	return groups
}

func (w *Window) machineGroup(c *native.Context, group workspaceGroup, p design.Palette) {
	machine, v := group.machine, group.view
	c = c.Key("machine-group:" + machine.ID)
	name := machineName(machine)
	collapsed := w.collapsedMachines[machine.ID] && strings.TrimSpace(w.sidebarFilter) == ""
	native.Column(c).FillWidth().Gap(1).Children(func() {
		native.Row(c).FillWidth().Height(26).AlignItems(native.Center).Gap(1).Children(func() {
			icon, disclosure := icons.Globe, icons.ChevronDown
			if machine.ID == "" {
				icon = icons.Terminal
			}
			label := "Collapse " + name
			if collapsed {
				disclosure, label = icons.ChevronRight, "Expand "+name
			}
			toggle := native.ButtonBase(c.Key("toggle")).Grow(1).MinWidth(0).FillHeight().Padding(0, sidebarRowInset).Radius(w.shape.Row).Label(label)
			w.controlState(toggle, p)
			toggle.Children(func() {
				native.Row(c).FillWidth().AlignItems(native.Center).Gap(7).Children(func() {
					native.Icon(c, icon).Size(13, 13).TextColor(p.Secondary)
					native.Text(c, name).FontSize(12).FontWeight(500).SingleLine().Grow(1).MinWidth(0).TextColor(p.Secondary)
					state, color := machineStatus(machine, v, p)
					native.Box(c.Key("status")).Size(6, 6).Shrink(0).Radius(3).Background(color).Label(state)
					native.Icon(c, disclosure).Size(11, 11).TextColor(p.Tertiary)
				})
			})
			if machine.ID != "" && machine.Enabled {
				toggle.ContextMenu(func(menu *native.Menu) {
					if menu.Item("Open Workspace").Chosen() {
						w.hooks.SelectMachineWorkspace(machine, "")
					}
					if menu.Item("Disconnect").Disabled(v.State == session.Disconnected).Chosen() && w.hooks.DisconnectMachine != nil {
						w.hooks.DisconnectMachine(machine.ID)
					}
				})
			}
			if toggle.Clicked() {
				if w.collapsedMachines == nil {
					w.collapsedMachines = make(map[string]bool)
				}
				w.collapsedMachines[machine.ID] = !collapsed
			}
			switch {
			case v.State == session.Ready && !v.Stale:
				if w.iconButton(c, "new-workspace", icons.Plus, "New workspace on "+name, p).Size(23, 23).Clicked() {
					w.hooks.SelectMachineWorkspace(machine, "")
					w.Dispatch("new_workspace")
				}
			case machine.Enabled && (v.State == session.Disconnected || v.State == session.Incompatible || v.State == session.Reconnecting):
				if w.iconButton(c, "retry", icons.RotateCw, "Connect to "+name, p).Size(23, 23).Clicked() {
					w.hooks.SelectMachineWorkspace(machine, "")
				}
			}
		})
		if collapsed {
			return
		}
		for _, row := range group.rows {
			w.workspace(c, row, p, &machine)
		}
		if len(group.rows) == 0 {
			state, _ := machineStatus(machine, v, p)
			if v.State == session.Ready {
				state = "No workspaces"
			}
			native.Text(c, state).FontSize(11).TextColor(p.Tertiary).Padding(1, 0, 3, sidebarRowInset+19)
		}
	})
}

func machineStatus(machine herdr.Machine, v app.View, p design.Palette) (string, native.Color) {
	switch {
	case machine.ID != "" && !machine.Enabled:
		return "Disabled", p.Tertiary
	case !v.Stale && v.State == session.Ready:
		return "Connected", p.Success
	case v.Error != "":
		return "Connection unavailable", p.Warning
	case v.State == session.Disconnected:
		return "Disconnected", p.Tertiary
	default:
		return "Connecting…", p.Secondary
	}
}

func (w *Window) remoteRecovery(c *native.Context, v app.View) {
	message := strings.ToLower(v.Error)
	if strings.Contains(message, "permission denied") || strings.Contains(message, "host key") || strings.Contains(message, "host identification") {
		if native.Button(c, "Review SSH…").Clicked() {
			w.machineCommand(herdr.MachineCommand{Action: "reconnect", ID: w.machine.ID})
		}
	} else if v.State == session.Incompatible || strings.Contains(message, "compatible herdr") || strings.Contains(message, "update herdr") {
		if native.Button(c, "Open Herdr Setup…").Clicked() {
			w.machineCommand(herdr.MachineCommand{Action: "open", Value: w.machine.Target, Session: w.machine.Session})
		}
	}
}
