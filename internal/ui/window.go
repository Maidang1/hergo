// Package ui renders App's read-only projection and dispatches local choices.
package ui

import (
	"context"
	"time"

	"strings"

	"github.com/Maidang1/hergo/internal/app"
	"github.com/Maidang1/hergo/internal/design"
	"github.com/Maidang1/hergo/internal/herdr"
	"github.com/Maidang1/hergo/internal/icons"
	"github.com/Maidang1/hergo/internal/input"
	"github.com/Maidang1/hergo/internal/session"
	native "github.com/egoist/mygo/ui"
)

type Window struct {
	app                 *app.App
	hooks               ActionHooks
	commandSurfaceState *commandSurfaceState
	commandContext      context.Context
	commandPost         func(func())
	machine             herdr.Machine
	machineGeneration   uint64
	collapsedMachines   map[string]bool
	retry               func()
	hidden              bool
	terminal            *terminalPanel
	controller          *actionController
	actionState         func(string, bool)
	projected           app.View
	projectionVersion   uint64
	viewportWidth       float32
	sidebarWidth        float32
	sidebarVisible      bool
	sidebarDragging     bool
	sidebarDragOffset   float32
	helpFocusPending    bool
	appearance          windowAppearance
	projectionValid     bool
	sidebarFilter       string
	sidebarFilterOn     bool
	sidebarFilterFocus  bool
	sidebarMenuOpen     bool
	tabMenuOpen         bool
	agentsGrouped       bool
	find                findState
	zen                 bool
	navigatorUses       []navigatorUse
	navigatorSessions   int
	settings            settingsUI
	details             detailsUI
	changes             changesUI
	outputWatch         outputWatchUI
	agentWatch          agentWatchUI
	extra               ExtraHooks
	agentView           string
	shareReminders      bool
	startupMode         string
	setupBusy           bool
	setupError          string
	setupLabel          string
	title               string
	manifests           manifestSettings
	shape               design.Shape
	toasts              app.Toasts
	// copied asks the next frame to show the copy confirmation, which
	// stays from copiedAt by the frames' clock.
	copied   bool
	copiedAt time.Time
}

func New(a *app.App, retry func()) *Window {
	return &Window{app: a, retry: retry, shape: design.SystemShapes(), sidebarWidth: 248, viewportWidth: 1200, sidebarVisible: true, agentsGrouped: true, agentView: "all", startupMode: "auto", appearance: windowAppearance{active: true}}
}

// SetInitialSettings applies the persisted settings before the first
// terminal attaches, and remembers the font size Actual Size returns to.
func (w *Window) SetInitialSettings(snapshot SettingsSnapshot) {
	w.settings.install(snapshot)
}

// SetFontSize steps the settings' font size and pushes the whole font to
// every attached terminal through the Font hook, which also persists it.
func (w *Window) SetFontSize(size float32) {
	size = clampFontSize(size)
	w.settings.snapshot.Font.Size = size
	w.settings.appliedFont.Size = size
	w.settings.size = float64(size)
	w.pushFont()
}

func (w *Window) pushFont() {
	if w.hooks.Font != nil {
		w.hooks.Font(w.settings.appliedFont)
	}
}

func (w *Window) pushCursor() {
	if w.hooks.Cursor != nil {
		w.hooks.Cursor(w.settings.snapshot.Cursor, w.settings.snapshot.CursorBlink)
	}
}

func clampFontSize(size float32) float32 { return max(8, min(48, size)) }

// applyFontZoom steps the terminal font size, as Herdr's and Kero's zoom
// commands do; a zero step returns to the persisted default.
func (w *Window) applyFontZoom(step float32) {
	if step == 0 {
		w.SetFontSize(w.settings.sizeDefault)
		return
	}
	w.SetFontSize(w.settings.snapshot.Font.Size + step)
}

// jumpToAttention cycles through the agents that need a reply, starting
// after the one currently selected, as Kero's ⌘J does.
func (w *Window) jumpToAttention() {
	v := w.currentView()
	var waiting []app.AgentRow
	for _, row := range v.Agents {
		if strings.EqualFold(row.Status, "blocked") {
			waiting = append(waiting, row)
		}
	}
	if len(waiting) == 0 {
		if w.controller != nil {
			w.controller.message = "No agent is waiting for you."
		}
		return
	}
	start := 0
	for i, row := range waiting {
		if row.Selected {
			start = i + 1
			break
		}
	}
	target := waiting[start%len(waiting)]
	w.app.SelectWorkspace(target.WorkspaceID)
	w.app.SelectPane(target.PaneID)
	w.BlurInput()
}

func (w *Window) currentView() app.View {
	if !w.projectionValid || w.projectionVersion != w.app.Version() {
		w.projected = w.app.View()
		w.projectionVersion = w.app.Version()
		w.projectionValid = true
	}
	return w.projected
}

func (w *Window) View(c *native.Context) {
	w.syncInput()
	w.syncChanges()
	w.SyncFeatureTargets()
	w.syncAgentWatch()
	w.syncWindowTitle(w.currentView())
	width, _ := c.Size()
	w.viewportWidth = width
	w.sidebarVisible = chromeLayout(width, w.sidebarWidth, w.hidden || w.zen).sidebarVisible
	if w.actionState != nil {
		for _, action := range Actions {
			w.actionState(action.ID, w.Can(action.ID))
		}
	}
	p := w.appearancePalette(c)
	v := w.currentView()
	root := native.Row(c).Fill().Padding(w.shape.Gap).Gap(w.shape.Gap).AlignItems(native.Stretch).TextColor(p.Text).FontSize(13)
	if v.PaneID == "" && !w.modalOpen() && !w.referenceOpen() && !root.FocusWithin() {
		root.Focus()
	}
	w.styleShell(c, root, p)
	root.HandleInput(func(ev native.InputEvent) bool {
		if ev.Kind == native.InputKeyDown && ev.Key == native.KeyEscape && w.details.open && !w.modalOpen() {
			w.details.open = false
			w.details.generation++
			w.details.busy = false
			return true
		}
		if ev.Kind != native.InputKeyDown || w.controller == nil || w.controller.bindingError != "" || w.modalOpen() || w.sidebarFilterOn || w.findOpen() || w.currentView().PaneID != "" {
			return false
		}
		label, ok := input.NativeKey(ev.Mods, ev.Key)
		if !ok {
			return false
		}
		r := w.controller.machine.Handle(label, false)
		if r.Action != "" {
			w.DispatchIndex(r.Action, r.Index)
		}
		return r.Consumed
	})
	root.Children(func() {
		if w.sidebarVisible {
			w.sidebar(c, v, p)
		}
		// A sidebar row can change the selected machine during this build.
		v = w.currentView()
		main := native.Column(c.Key("main-area")).Grow(1).MinWidth(0).AlignItems(native.Stretch)
		main.Children(func() {
			// One white panel holds the toolbar and the terminals, as a Mac
			// window's toolbar and content share one surface.
			content := native.Column(c.Key("terminal-content")).Label("Terminal content").Grow(1).MinWidth(0).AlignItems(native.Stretch)
			// The panel floats on the material: a broad, faint shadow and
			// a tight contact one, as a Mac window's, and in dark mode a
			// hairline of light along its top edge.
			content.Radius(w.shape.Panel).Background(p.Content).Border(1, p.Border).Shadow(0, 8, 24, 0, p.ContentShadow).Shadow(0, 0, 1, 0, p.ContentShadow).Clip()
			if p.Highlight.A > 0 {
				content.InsetShadow(0, 1, 0, 0, p.Highlight)
			}
			content.Children(func() {
				w.toolbar(c, v, p)
				w.actionBar(c, v, p)
				w.shortcutPanel(c, p)
				if v.Stale && v.Error != "" && !herdrMissing(v) {
					native.Row(c).Padding(10, 16).Gap(12).AlignItems(native.Center).Children(func() {
						native.Icon(c, icons.Unplug).Size(16, 16).TextColor(p.Danger)
						native.Text(c, v.Error).TextColor(p.Danger).Grow(1)
						if native.Button(c, "Retry").Label("Retry connection").Clicked() && w.retry != nil {
							w.retry()
						}
						if w.machine.ID != "" {
							w.remoteRecovery(c, v)
						}
					})
					if !v.Updated.IsZero() {
						native.Text(c, "Last synced "+v.Updated.Format("15:04:05")).FontSize(12).TextColor(p.Secondary).Padding(0, 16, 8, 16)
					}
				}
				if w.details.open {
					w.detailsView(c, p)
				} else if w.changes.open {
					w.changesView(c, p)
				} else if w.commandSurfaceState != nil {
					w.commandSurface(c, p)
				} else {
					w.content(c, v, p)
				}
			})
		})
	})
	w.notificationToast(c, p)
	w.copyConfirmation(c, p)
	if w.referenceOpen() && !w.zen {
		w.referencePanel(c, p)
	}
	w.shortcutDialog(c, p)
}

func (w *Window) content(c *native.Context, v app.View, p design.Palette) {
	if len(v.Rows) == 0 {
		if w.terminal != nil {
			w.DetachTerminal()
		}
		if herdrMissing(v) {
			w.herdrMissingView(c, p)
			return
		}
		title, detail := "Connecting to Herdr…", "Waiting for the local session."
		if w.machine.ID != "" {
			detail = "Connecting to " + machineName(w.machine) + " over SSH."
			if v.State == session.Connecting {
				title = "Connecting over SSH…"
			}
		}
		if v.State == session.Ready {
			title = "No workspaces"
			detail = "Press the prefix then Shift+N to create a workspace."
		} else if v.State == session.Incompatible {
			title = "This Herdr session is unavailable"
			detail = "Check the connection details above and retry."
		} else if v.Error != "" {
			title = "Connection interrupted"
			detail = "Your session will appear when the connection is restored."
		}
		native.Column(c).Grow(1).FillWidth().Center().Gap(8).Padding(24).Children(func() {
			native.Text(c, title).FontSize(16).Bold()
			native.Text(c, detail).TextColor(p.Secondary)
			if w.machine.ID != "" && v.State != session.Ready {
				label := "Disconnect"
				if v.State == session.Connecting {
					label = "Cancel"
				}
				if native.Button(c, label).Clicked() && w.hooks.DisconnectMachine != nil {
					w.hooks.DisconnectMachine(w.machine.ID)
				}
			}
		})
		return
	}
	if w.terminal != nil {
		w.terminalContent(c, v, p)
		return
	}
	native.Scroll(c).Grow(1).Children(func() {
		native.Column(c).Padding(20, 16).Gap(12).Children(func() {
			if len(v.Panes) == 0 {
				native.Text(c, "No panes in this tab").TextColor(p.Secondary)
			}
			for _, pane := range v.Panes {
				row := native.ButtonBase(c.Key("detail:" + pane.ID)).FillWidth().Radius(w.shape.Row).Padding(14).Label(paneDescription(pane))
				if pane.Selected {
					row.Background(p.Inset)
				} else if row.Hovered() {
					row.Background(p.Hover)
				}
				row.Children(func() {
					native.Row(c).FillWidth().Gap(12).AlignItems(native.Center).Children(func() {
						agentMark(c, pane.Agent, 18, p.Secondary)
						native.Column(c).Grow(1).MinWidth(0).Gap(4).Children(func() {
							native.Text(c, pane.Title).FontSize(13).SingleLine()
							if pane.Agent != "" {
								native.Text(c, pane.Agent).FontSize(12).TextColor(p.Secondary)
							}
							if pane.CWD != "" {
								native.Text(c, pane.CWD).FontSize(12).TextColor(p.Secondary).Selectable().SingleLine()
							}
						})
						w.stateIcon(c, pane.Title, pane.Status)
					})
				})
				if row.Clicked() {
					w.app.SelectPane(pane.ID)
					w.BlurInput()
				}
			}
		})
	})
}

func (w *Window) stateIcon(c *native.Context, name, value string) {
	p := design.Colors(c.Theme().Dark)
	if a := &w.appearance; a.lightColors != nil {
		resolved := a.lightColors
		if a.dark && a.darkColors != nil {
			resolved = a.darkColors
		}
		p = resolved.Colors
	}
	icon, color, label := statusFromPalette(value, p)
	native.Icon(c, icon).Size(14, 14).TextColor(color).Label(name + " · " + label)
}
func statusLabel(value string) string {
	switch strings.ToLower(value) {
	case "working":
		return "Working"
	case "idle":
		return "Idle"
	case "blocked":
		return "Waiting for reply"
	case "done":
		return "Done"
	case "", "unknown":
		return "Unknown"
	default:
		return "Unknown (" + value + ")"
	}
}
func status(value string, dark bool) (*native.SVG, native.Color, string) {
	return statusFromPalette(value, design.Colors(dark))
}

func statusFromPalette(value string, p design.Palette) (*native.SVG, native.Color, string) {
	label := statusLabel(value)
	switch strings.ToLower(value) {
	case "working":
		return icons.Activity, p.Working, label
	case "idle":
		return icons.Circle, p.Idle, label
	case "blocked":
		return icons.MessageCircle, p.Warning, label
	case "done":
		return icons.Check, p.Success, label
	default:
		return icons.CircleHelp, p.Idle, label
	}
}
func paneDescription(pane app.PaneRow) string {
	label := pane.Title
	if pane.Agent != "" {
		label += " · " + pane.Agent
	}
	return label + " · " + statusLabel(pane.Status)
}

func (w *Window) SelectionRevision() uint64 { return w.app.ViewRevision() }

// WindowActive reports whether the window currently holds the system
// focus, for callers that stay quiet while the user is watching.
func (w *Window) WindowActive() bool { return w.appearance.active }

// JumpTo selects a workspace and the pane inside it, as a notification
// click does.
func (w *Window) JumpTo(workspaceID, paneID string) {
	w.app.SelectWorkspace(workspaceID)
	w.app.SelectPane(paneID)
	w.BlurInput()
}
