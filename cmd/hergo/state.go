package main

import (
	"context"
	"crypto/sha256"
	"encoding/json"
	"errors"
	"fmt"
	"log"
	"os"
	"os/exec"
	"runtime"
	"sync"
	"sync/atomic"
	"time"

	"github.com/Maidang1/hergo/internal/app"
	"github.com/Maidang1/hergo/internal/design"
	"github.com/Maidang1/hergo/internal/endpoint"
	"github.com/Maidang1/hergo/internal/herdr"
	"github.com/Maidang1/hergo/internal/input"
	"github.com/Maidang1/hergo/internal/prefs"
	"github.com/Maidang1/hergo/internal/session"
	"github.com/Maidang1/hergo/internal/sidebarinfo"
	"github.com/Maidang1/hergo/internal/terminalhost"
	view "github.com/Maidang1/hergo/internal/ui"
	"github.com/egoist/mygo"
	"github.com/egoist/mygo/plugins/terminal"
	"github.com/egoist/mygo/plugins/updater"
	"github.com/egoist/mygo/transfer"
	native "github.com/egoist/mygo/ui"
)

func runStateWindow(socket, binary string, closeAfter time.Duration, nativeSurface bool, settings *prefs.Store, install *installationWatch) {
	home, err := os.UserHomeDir()
	if err != nil {
		log.Fatal(err)
	}
	target, err := herdr.ResolveTarget(socket, home, os.Getenv)
	if err != nil {
		log.Fatal(err)
	}
	// Notification delivery starts from Herdr's own [ui.toast], as the
	// terminal client would deliver them, until chosen in Settings.
	settings.InheritToast(prefs.HerdrToast(configPath()))
	// The saved appearance applies before the first window exists, as the
	// framework's SetSource contract expects.
	mygo.Theme.SetSource(mygo.ThemeSource(settings.Settings().WindowTheme))
	ctx, cancel := context.WithCancel(context.Background())
	defer cancel()
	a := app.New()
	resolvedBinary := binary
	if found := install.Get(); found.Path != "" {
		resolvedBinary = found.Path
	}
	// Herdr can be installed, or a path chosen, after this window exists.
	// Hooks that run it read the path then, not the one found at launch.
	herdrPath := func() string {
		if p := install.Get().Path; p != "" {
			return p
		}
		return binary
	}
	var host *terminalhost.Host
	var active *workspaceRuntime
	runtimes := map[string]*workspaceRuntime{}
	var notifier *notifier
	var settingsWin *mygo.Window
	var closed atomic.Bool
	var cleanup sync.WaitGroup
	mygo.App.WhenReady(func() {
		var win *mygo.Window
		screen := view.New(a, nil)
		bindings, bindingErr := input.LoadBindings("")
		screen.ConfigureBindings(bindings, bindingErr)
		post := func(fn func()) {
			if !closed.Load() {
				win.Update(func() {
					if !closed.Load() {
						fn()
					}
				})
			}
		}
		notifier = newNotifier(func(n app.Notice) { post(func() { screen.OpenNotice(n) }) })
		persisted := settings.Settings()
		notifier.SetEnabled(persisted.Toast.Delivery != "off")
		// pumpNotifications delivers Herdr's notices outside frames too, so
		// system notifications reach a hidden window's user on time.
		var pumpTimer *time.Timer
		var pumpNotifications func()
		pumpNotifications = func() {
			if pumpTimer != nil {
				pumpTimer.Stop()
				pumpTimer = nil
			}
			if wake := screen.PumpNotifications(); wake > 0 {
				pumpTimer = time.AfterFunc(wake, func() { post(pumpNotifications) })
			}
		}
		font := terminal.Font{Family: persisted.FontFamily, Size: persisted.FontSize, Weight: persisted.FontWeight, LineHeight: persisted.LineHeight}
		contrast, optionAsAlt := persisted.MinimumContrast, persisted.OptionAsAlt
		cursor, noBlink := cursorStyle(persisted.Cursor), !persisted.CursorBlink
		copyOnSelect := terminal.CopyOnSelectNone
		if persisted.CopyOnSelect {
			copyOnSelect = terminal.CopyOnSelectClipboard
		}
		screen.SetInitialSettings(view.SettingsSnapshot{Theme: persisted.WindowTheme, ColorScheme: persisted.ColorScheme, Font: font, CopyOnSelect: persisted.CopyOnSelect, MinimumContrast: persisted.MinimumContrast, OptionAsAlt: persisted.OptionAsAlt, Cursor: persisted.Cursor, CursorBlink: persisted.CursorBlink, Toast: view.ToastSettings{Delivery: persisted.Toast.Delivery, Position: persisted.Toast.Position, DelaySeconds: persisted.Toast.DelaySeconds}})
		screen.SetReducedTransparency(mygo.Theme.Preferences().ReduceTransparency)
		win = mygo.NewWindow(mygo.WindowOptions{Title: "Hergo", Width: 1200, Height: 800, MinWidth: 820, MinHeight: 560, TitleBarStyle: platformTitleBar(), TitleBarHeight: 44, Vibrancy: windowMaterial(), Content: native.View(screen.View)})
		persist := func(fn func(*prefs.Settings)) {
			go func() {
				if _, err := settings.Update(fn); err != nil {
					log.Printf("prefs: %v", err)
				}
			}()
		}
		openSettings := func() {
			screen.RefreshIntegrations()
			if settingsWin != nil {
				settingsWin.Focus()
				return
			}
			settingsWin = mygo.NewWindow(mygo.WindowOptions{Title: "Settings", Width: 720, Height: 520, MinWidth: 560, MinHeight: 420, StateKey: "settings", TitleBarStyle: platformTitleBar(), TitleBarHeight: 44, Vibrancy: windowMaterial(), Content: native.View(screen.SettingsView)})
			settingsWin.OnClosed(func() { settingsWin = nil })
		}
		screen.SetCommandContext(ctx, post)
		hooks := view.ActionHooks{Detach: func() { win.Close() }, WriteClipboard: func(text string) error { return mygo.Clipboard.Write(transfer.TextData(text)) }}
		hooks.Settings = func() error { openSettings(); return nil }
		integrationPost := func(fn func()) {
			post(func() {
				fn()
				if settingsWin != nil {
					settingsWin.Update(func() {})
				}
			})
		}
		hooks.Integrations = func(done func([]herdr.Integration, error)) {
			go func() {
				entries, err := herdr.ListIntegrations(ctx, target)
				integrationPost(func() { done(entries, err) })
			}()
		}
		hooks.IntegrationChange = func(action, agent string, done func([]string, error)) {
			go func() {
				messages, err := herdr.ChangeIntegration(ctx, target, action, agent)
				integrationPost(func() { done(messages, err) })
			}()
		}
		installMachineHooks(&hooks, ctx, screen, integrationPost, herdrPath, win.Focus)
		configureExtra := func(extra view.ExtraHooks) view.ExtraHooks {
			extra.WindowTitle = func(title string) { win.SetTitle(title) }
			extra.InstallHerdr = func(done func(error)) {
				go func() {
					err := herdr.Install(ctx)
					if err != nil {
						post(func() { done(err) })
						return
					}
					install.Use("herdr")
					found := install.Refresh(ctx)
					err = readyInstallation(found)
					if errors.Is(err, herdr.ErrNotInstalled) {
						err = fmt.Errorf("Herdr installed, but Hergo could not find it. Choose the executable instead")
					}
					post(func() { done(err) })
				}()
			}
			extra.UpdateHerdr = func(done func(error)) {
				go func() {
					err := herdr.Update(ctx, target, install.Get().Path)
					if err == nil {
						found := install.Refresh(ctx)
						err = readyInstallation(found)
						if err == nil && found.Outdated() {
							err = fmt.Errorf("%s was not replaced; Hergo needs Herdr %s or later", found.Version, herdr.CompatibleVersion)
						}
					}
					integrationPost(func() { done(err) })
				}()
			}
			extra.ServerVersion = func() string {
				if active == nil || active.session == nil || active.machine.ID != "" {
					return ""
				}
				return serverVersion(active.session)
			}
			extra.ChooseHerdr = func(done func(error)) {
				go func() {
					opts := mygo.OpenDialogOptions{Parent: win, Title: "Choose Herdr", ButtonLabel: "Use Herdr", Message: "Select the herdr executable."}
					if runtime.GOOS == "windows" {
						opts.Filters = []mygo.FileFilter{{Name: "Programs", Extensions: []string{"exe"}}}
					}
					paths, err := mygo.Dialog.Open(opts)
					if err != nil {
						post(func() { done(err) })
						return
					}
					if len(paths) == 0 {
						post(func() { done(herdr.ErrSetupCanceled) })
						return
					}
					install.Use(paths[0])
					found := install.Refresh(ctx)
					err = readyInstallation(found)
					if errors.Is(err, herdr.ErrNotInstalled) {
						err = fmt.Errorf("%s is not a usable Herdr executable", paths[0])
					}
					post(func() { done(err) })
				}()
			}
			extra.PlainTerminal = func() error {
				openPlainWindow(plainWindowConfig{settings: settings, install: install, connect: func() error { win.Focus(); return nil }})
				return nil
			}
			return extra
		}
		extra := configureExtra(view.ExtraHooks{})
		screen.SetExtraState(view.ExtraState{AgentView: persisted.AgentView, ShareReminders: persisted.ShareReminders, StartupMode: persisted.StartupMode})
		if persisted.AgentView != "" && persisted.AgentView != "all" {
			// Herdr forgets the view when it restarts; share it again.
			go func() {
				if err := herdr.SetAgentView(ctx, target, herdr.AgentViewPresetByID(persisted.AgentView)); err != nil {
					log.Printf("agent view: %v", err)
				}
			}()
		}
		hooks.ManageMachines = func() {
			screen.ShowMachinesPage()
			openSettings()
			settingsWin.Update(func() {})
		}
		hooks.EditConfig = func() error { return editHerdrConfig(herdrPath(), target, screen) }
		hooks.Font = func(f terminal.Font) {
			font = f
			if host != nil {
				host.SetFont(f)
			}
			persist(func(v *prefs.Settings) {
				v.FontFamily, v.FontSize, v.FontWeight, v.LineHeight = f.Family, f.Size, f.Weight, f.LineHeight
			})
		}
		var selectedTheme *terminal.Theme
		activeScheme := persisted.ColorScheme
		applyColors := func(name string) error {
			var light, dark *design.HerdrTheme
			if name != "native" && name != "" {
				var err error
				light, dark, err = design.HerdrThemes(configPath(), name)
				if err != nil {
					return err
				}
			}
			activeScheme = name
			screen.SetColorThemes(light, dark)
			// Context.Dark reflects the chosen palette, which can differ from
			// the system slot. Resolve that slot before passing terminal colors.
			selected := light
			if mygo.Theme.IsDark() {
				selected = dark
			}
			colors := terminalColorTheme(selected)
			selectedTheme = colors
			if host != nil {
				host.SetTheme(colors, colors)
			}
			post(func() {})
			if settingsWin != nil {
				settingsWin.Update(func() {})
			}
			return nil
		}
		if err := applyColors(persisted.ColorScheme); err != nil {
			log.Printf("colors: %v", err)
		}
		go watchHerdrColors(ctx, configPath(), time.Second, func() {
			post(func() {
				if activeScheme != "herdr" {
					return
				}
				if err := applyColors("herdr"); err != nil {
					log.Printf("colors: %v", err)
				}
			})
		})
		hooks.ColorScheme = func(name string) error {
			if err := applyColors(name); err != nil {
				return err
			}
			persist(func(v *prefs.Settings) { v.ColorScheme = name })
			return nil
		}
		hooks.Theme = func(source string) {
			mygo.Theme.SetSource(mygo.ThemeSource(source))
			persist(func(v *prefs.Settings) { v.WindowTheme = source })
		}
		hooks.CopyOnSelect = func(enabled bool) {
			behavior := terminal.CopyOnSelectNone
			if enabled {
				behavior = terminal.CopyOnSelectClipboard
			}
			copyOnSelect = behavior
			if host != nil {
				host.SetCopyOnSelect(behavior)
			}
			persist(func(v *prefs.Settings) { v.CopyOnSelect = enabled })
		}
		hooks.MinimumContrast = func(ratio float32) {
			contrast = ratio
			if host != nil {
				host.SetMinimumContrast(ratio)
			}
			persist(func(v *prefs.Settings) { v.MinimumContrast = ratio })
		}
		hooks.OptionAsAlt = func(on bool) {
			optionAsAlt = on
			if host != nil {
				host.SetOptionAsAlt(on)
			}
			persist(func(v *prefs.Settings) { v.OptionAsAlt = on })
		}
		hooks.Cursor = func(style string, blink bool) {
			cursor, noBlink = cursorStyle(style), !blink
			if host != nil {
				host.SetCursor(cursor, noBlink)
			}
			persist(func(v *prefs.Settings) { v.Cursor, v.CursorBlink = style, blink })
		}
		hooks.Notifications = func(t view.ToastSettings) {
			notifier.SetEnabled(t.Delivery != "off")
			persist(func(v *prefs.Settings) {
				v.Toast = prefs.Toast{Delivery: t.Delivery, Position: t.Position, DelaySeconds: t.DelaySeconds}
			})
			// The main window's toast and queue follow the change now.
			post(pumpNotifications)
		}
		hooks.PostNotification = func(notice app.Notice) {
			notice.TargetID = a.Publication().TargetID
			notifier.Post(notice)
		}
		updatesEnabled := mygo.Updater.Enabled()
		versions := newVersionWatch()
		hooks.UpdateSettings = func() view.UpdateSettings {
			return view.UpdateSettings{
				Version: mygo.App.Version(), Enabled: updatesEnabled,
				AutomaticChecks: updater.AutomaticChecks(), AutomaticDownloads: updater.AutomaticDownloads(),
				LastCheck: updater.LastCheck(),
			}
		}
		hooks.UpdateNotice = versions.notice
		hooks.CheckForUpdates = updater.CheckForUpdates
		hooks.AutomaticUpdateChecks = func(on bool) {
			updater.SetAutomaticChecks(on)
			versions.poke()
		}
		hooks.AutomaticUpdateDownloads = updater.SetAutomaticDownloads
		offUpdates := updater.OnChange(func() {
			post(func() {})
			if settingsWin != nil {
				settingsWin.Update(func() {})
			}
		})
		go versions.run(ctx, func() bool {
			return mygo.Updater.Enabled() && updater.AutomaticChecks()
		}, func(ctx context.Context) (string, error) {
			up, err := mygo.Updater.Check(ctx)
			if err != nil {
				if errors.Is(err, mygo.ErrUpdatesDisabled) {
					return "", nil
				}
				return "", err
			}
			if up == nil {
				return "", nil
			}
			return up.Version, nil
		}, func() { post(func() {}) })
		var releaseFront context.CancelFunc
		var startMachine func(herdr.Machine) *workspaceRuntime
		var showMachine func(*workspaceRuntime)
		var openWorkspace func(herdr.Machine, string)

		retire := func(r *workspaceRuntime) {
			if r.ctx.Err() == nil {
				r.cancel()
				cleanup.Go(r.close)
			}
		}
		bindFront := func(r *workspaceRuntime) {
			if r.host == nil || r.ctx.Err() != nil {
				return
			}
			frontCtx, stop := context.WithCancel(r.ctx)
			releaseFront = stop
			frontPost := func(fn func()) {
				r.post(func() {
					if frontCtx.Err() == nil {
						fn()
					}
				})
			}
			settingsPost := func(fn func()) {
				frontPost(func() {
					fn()
					if settingsWin != nil {
						settingsWin.Update(func() {})
					}
				})
			}
			host = r.host
			host.SetFont(font)
			host.SetTheme(selectedTheme, selectedTheme)
			host.SetCopyOnSelect(copyOnSelect)
			host.SetMinimumContrast(contrast)
			host.SetOptionAsAlt(optionAsAlt)
			host.SetCursor(cursor, noBlink)
			screen.ConnectTerminal(host, r.session, frontCtx, frontPost)
			if r.machine.ID != "" {
				return
			}
			keyboard := &keyboardEndpoint{}
			runtimeHooks := hooks
			keyHooks := keyboardHooks(frontCtx, r.session, keyboard, screen, frontPost, func() { win.Close() }, herdrPath, target)
			runtimeHooks.RevealPath, runtimeHooks.ReadImage = keyHooks.RevealPath, keyHooks.ReadImage
			runtimeHooks.EditText, runtimeHooks.PasteImage = keyHooks.EditText, keyHooks.PasteImage
			runtimeHooks.InvokeCommand, runtimeHooks.Notices = keyHooks.InvokeCommand, keyHooks.Notices
			installFeatureHooks(&runtimeHooks, frontCtx, r.session, target, screen, settingsPost, herdrPath)
			screen.SetActionHooks(runtimeHooks)
			screen.SetExtraHooks(configureExtra(installExtraHooks(frontCtx, r.session, target, settingsPost, settings, install.Get, resolvedBinary)))
			go keyboard.run(frontCtx, target.Socket, func() { frontPost(pumpNotifications) })
		}
		showMachine = func(r *workspaceRuntime) {
			if active == r {
				return
			}
			if active != nil {
				active.front.Store(false)
				active.app.ClearViewIntents()
			}
			if releaseFront != nil {
				releaseFront()
				releaseFront = nil
			}
			active, a, host = r, r.app, nil
			r.front.Store(true)
			screen.SetWorkspaceMachine(r.machine, a, func(machine herdr.Machine) {
				id := a.View().WorkspaceID
				retire(active)
				openWorkspace(machine, id)
			})
			screen.SetActionHooks(hooks)
			screen.SetExtraHooks(extra)
			notifier.Clear()
			notifier.Step(a.Publication())
			bindFront(r)
		}
		startMachine = func(machine herdr.Machine) *workspaceRuntime {
			r := newWorkspaceRuntime(ctx, machine)
			runtimes[machine.ID] = r
			r.post = func(fn func()) {
				post(func() {
					if r.ctx.Err() == nil && runtimes[machine.ID] == r {
						fn()
					}
				})
			}
			fail := func(err error, state session.State) {
				r.post(func() {
					value := r.app.Publication()
					value.State, value.Stale, value.Error = state, true, err.Error()
					r.app.Update(value)
					if active == r {
						screen.DetachTerminal()
						host = nil
						notifier.Step(value)
					}
					retire(r)
				})
			}
			connect := func(destination herdr.Target, surface *endpoint.Client) {
				r.session = session.New(destination)
				r.host = terminalhost.New(terminalhost.Config{
					NativeSurface: nativeSurface, RemoteSurface: surface, Binary: herdrPath(), Target: destination,
					Env: os.Environ(), Font: font, Theme: selectedTheme, DarkTheme: selectedTheme,
					CopyOnSelect: copyOnSelect, MinimumContrast: contrast,
					OptionAsAlt: optionAsAlt, Cursor: cursor, NoBlink: noBlink,
					Post: r.post, Changed: func() {
						if r.front.Load() {
							r.post(func() {})
						}
					},
					OnScroll: screen.Scroll, OnKey: screen.Key, OnPaste: screen.Paste,
					SurfaceLost: func(err error) { fail(err, session.Disconnected) },
					AcceptRemoteInput: func() bool {
						p := r.session.Latest()
						return r.front.Load() && r.ctx.Err() == nil && p.State == session.Ready && !p.Stale
					},
				})
				if !destination.Remote() {
					r.sidebar = sidebarinfo.New(destination, func(p sidebarinfo.Publication) {
						r.post(func() { r.app.UpdateSidebar(p) })
					})
				}
				if active == r {
					bindFront(r)
				}
			}
			publish := func(latest session.PublishedSnapshot) {
				if machine.ID != "" && (latest.State == session.Incompatible || latest.State == session.Reconnecting && latest.Snapshot == nil) {
					fail(errors.New(latest.Error), latest.State)
					return
				}
				r.app.Update(latest)
				if latest.State == session.Ready && r.pendingWorkspace != "" {
					r.app.SelectWorkspace(r.pendingWorkspace)
					r.pendingWorkspace = ""
				}
				if active == r {
					screen.SyncFeatureTargets()
					notifier.Step(latest)
				}
				if r.sidebar != nil {
					r.sidebar.Update(latest)
				}
				log.Printf("session target=%d epoch=%d revision=%d state=%s", latest.TargetID, latest.Epoch, latest.Revision, latest.State)
			}
			if machine.ID == "" {
				connect(target, nil)
				cleanup.Go(func() {
					err := startLocalWorkspace(r.ctx, target, socket, install)
					r.post(func() {
						if err != nil {
							fail(err, session.Incompatible)
							return
						}
						r.host.SetBinary(herdrPath())
						r.start(publish)
					})
				})
				return r
			}
			cleanup.Go(func() {
				destination, err := herdr.OpenSSH(r.ctx, machine)
				if err != nil {
					fail(err, session.Disconnected)
					return
				}
				surface := endpoint.NewRemoteSurface(destination.DialSurface)
				if err := surface.Start(r.ctx); err != nil {
					state := session.Disconnected
					if errors.Is(err, endpoint.ErrIncompatible) {
						state = session.Incompatible
					}
					fail(err, state)
					return
				}
				r.post(func() {
					connect(destination, surface)
					r.start(publish)
				})
			})
			return r
		}
		openWorkspace = func(machine herdr.Machine, workspace string) {
			if closed.Load() || (machine.ID != "" && !machine.Enabled) {
				return
			}
			r := runtimes[machine.ID]
			if r == nil || r.ctx.Err() != nil {
				r = startMachine(machine)
			}
			if workspace != "" {
				if r.app.Publication().State == session.Ready {
					r.app.SelectWorkspace(workspace)
				} else {
					r.pendingWorkspace = workspace
				}
			}
			showMachine(r)
		}
		hooks.SelectMachine = func(machine herdr.Machine) {
			openWorkspace(machine, "")
			win.Focus()
		}
		hooks.SelectMachineWorkspace = openWorkspace
		hooks.MachineView = func(id string) app.View {
			if r := runtimes[id]; r != nil {
				return r.app.View()
			}
			return app.View{State: session.Disconnected, Stale: true}
		}
		hooks.DisconnectMachine = func(id string) {
			r := runtimes[id]
			if r == nil || id == "" {
				return
			}
			if r == active {
				openWorkspace(herdr.Machine{}, "")
			}
			retire(r)
			value := r.app.Publication()
			value.State, value.Stale, value.Error = session.Disconnected, true, ""
			r.app.Update(value)
		}
		hooks.MachineCatalogChanged = func(machines []herdr.Machine) {
			enabled := make(map[string]bool, len(machines))
			for _, machine := range machines {
				if machine.Enabled {
					enabled[machine.ID] = true
					if r := runtimes[machine.ID]; r != nil {
						r.machine = machine
					} else {
						startMachine(machine)
					}
				}
			}
			for id := range runtimes {
				if id == "" || enabled[id] {
					continue
				}
				hooks.DisconnectMachine(id)
				delete(runtimes, id)
			}
		}
		screen.SetActionHooks(hooks)
		win.OnBlur(func() { post(func() { screen.SetWindowActive(false) }) })
		win.OnFocus(func() { post(func() { screen.SetWindowActive(true); notifier.Clear() }) })
		themeItems := map[mygo.ThemeSource]*mygo.MenuItem{}
		offAppearance := mygo.Theme.OnUpdated(func() {
			if closed.Load() {
				return
			}
			if err := applyColors(activeScheme); err != nil {
				log.Printf("colors: %v", err)
			}
			reduced := mygo.Theme.Preferences().ReduceTransparency
			for source, item := range themeItems {
				item.SetChecked(source == mygo.Theme.Source())
			}
			win.SetVibrancy(windowMaterial())
			if settingsWin != nil {
				settingsWin.SetVibrancy(windowMaterial())
			}
			post(func() { screen.SetReducedTransparency(reduced) })
		})
		menuItems := map[string]*mygo.MenuItem{}
		menuEnabled := map[string]bool{}
		menuLabels := map[string]string{}
		// Window-level commands keep their direct key equivalents, as Herdr
		// and Kero do; the prefix chords remain Herdr's own layer beneath,
		// shown after each title.
		accelerators := view.DirectKeys
		commandItem := func(id string) *mygo.MenuItem {
			label := screen.MenuLabel(id)
			click := func(_ *mygo.MenuItem, front *mygo.Window) {
				// A plain terminal window in front takes the tab commands
				// it has; Herdr's window keeps the rest.
				if plainScreen := plainFront(front); plainScreen != nil {
					switch id {
					case "new_tab", "next_tab", "previous_tab":
						front.Update(func() { plainScreen.Command(id) })
						return
					}
				}
				post(func() { screen.Dispatch(id) })
			}
			if id == "close_pane" {
				// ⌘W closes the window in front when that is not the
				// terminal window, as Settings; it never reaches past it.
				click = func(_ *mygo.MenuItem, front *mygo.Window) {
					if plainScreen := plainFront(front); plainScreen != nil {
						front.Update(func() { plainScreen.Command("close_tab") })
						return
					}
					if front != nil && front != win {
						front.Close()
						return
					}
					post(screen.ClosePaneKey)
				}
			}
			item := &mygo.MenuItem{Label: label, Accelerator: accelerators[id], Disabled: !screen.Can(id), Click: click}
			menuItems[id] = item
			menuEnabled[id] = !item.Disabled
			menuLabels[id] = label
			return item
		}
		sections := map[string][]*mygo.MenuItem{}
		for _, section := range view.MenuBar {
			var items []*mygo.MenuItem
			for i, group := range section.Groups {
				if i > 0 {
					items = append(items, &mygo.MenuItem{Type: mygo.MenuItemSeparator})
				}
				for _, id := range group {
					items = append(items, commandItem(id))
				}
			}
			sections[section.Title] = items
		}
		var tabNumbers []*mygo.MenuItem
		for n := 1; n <= 9; n++ {
			label := fmt.Sprintf("Tab %d", n)
			if n == 9 {
				label = "Last Tab"
			}
			tabNumbers = append(tabNumbers, &mygo.MenuItem{Label: label, Accelerator: view.TabNumberAccelerator(n), Click: func(_ *mygo.MenuItem, _ *mygo.Window) { post(func() { screen.SelectTabNumber(n) }) }})
		}
		sections["Tab"] = append(sections["Tab"], &mygo.MenuItem{Type: mygo.MenuItemSeparator}, &mygo.MenuItem{Label: "Select Tab", Submenu: tabNumbers})
		helpItems := []*mygo.MenuItem{commandItem("help")}
		plainItem := &mygo.MenuItem{Label: "New Plain Terminal Window", Click: func(*mygo.MenuItem, *mygo.Window) { post(func() { extra.PlainTerminal() }) }}
		appItems := []*mygo.MenuItem{{Role: mygo.RoleAbout}, updater.MenuItem(), {Type: mygo.MenuItemSeparator}, commandItem("settings"), plainItem, {Type: mygo.MenuItemSeparator}, {Role: mygo.RoleServices}, {Type: mygo.MenuItemSeparator}, {Role: mygo.RoleHide}, {Role: mygo.RoleHideOthers}, {Role: mygo.RoleUnhide}, {Type: mygo.MenuItemSeparator}, {Role: mygo.RoleQuit}}
		appearanceItems := []*mygo.MenuItem{}
		for _, choice := range []struct {
			label  string
			source mygo.ThemeSource
		}{{"System", mygo.ThemeSystem}, {"Light", mygo.ThemeLight}, {"Dark", mygo.ThemeDark}} {
			source := choice.source
			item := &mygo.MenuItem{Label: choice.label, Type: mygo.MenuItemRadio, Checked: mygo.Theme.Source() == source, Click: func(_ *mygo.MenuItem, _ *mygo.Window) {
				mygo.Theme.SetSource(source)
				go func() {
					if _, err := settings.Update(func(v *prefs.Settings) { v.WindowTheme = string(source) }); err != nil {
						log.Printf("prefs: %v", err)
					}
				}()
			}}
			themeItems[source] = item
			appearanceItems = append(appearanceItems, item)
		}
		sections["View"] = append(sections["View"], &mygo.MenuItem{Type: mygo.MenuItemSeparator}, &mygo.MenuItem{Label: "Appearance", Submenu: appearanceItems})
		screen.SetActionStateChanged(func(id string, enabled bool) {
			item, ok := menuItems[id]
			if !ok {
				return
			}
			label := screen.MenuLabel(id)
			if menuLabels[id] != label {
				menuLabels[id] = label
				item.SetLabel(label)
			}
			if menuEnabled[id] != enabled {
				menuEnabled[id] = enabled
				item.SetEnabled(enabled)
			}
		})
		mygo.App.SetMenu(mygo.NewMenu([]*mygo.MenuItem{{Label: "Hergo", Submenu: appItems}, platformEditMenu(), {Label: "Workspace", Submenu: sections["Workspace"]}, {Label: "Tab", Submenu: sections["Tab"]}, {Label: "Pane", Submenu: sections["Pane"]}, {Label: "Go", Submenu: sections["Go"]}, {Label: "View", Submenu: sections["View"]}, {Role: mygo.RoleWindowMenu}, {Label: "Help", Submenu: helpItems}}))
		win.OnClosed(func() {
			offUpdates()
			offAppearance()
			screen.CloseCommandSurface()
			screen.DetachTerminal()
			closed.Store(true)
			for _, r := range runtimes {
				retire(r)
			}
			active = nil
			cancel()
			// Settings shares this window's session and async callbacks; it
			// cannot keep managing integrations after that session closes.
			if settingsWin != nil {
				settingsWin.Close()
			}
		})
		openWorkspace(herdr.Machine{}, "")
		screen.LoadMachineCatalog()
		if closeAfter > 0 {
			time.AfterFunc(closeAfter, func() {
				if !closed.Load() {
					win.Update(func() {
						if !closed.Load() {
							win.Close()
						}
					})
				}
			})
		}
	})
	if err := mygo.App.Run(); err != nil {
		log.Print(err)
	}
	closed.Store(true)
	shutdown, stop := context.WithTimeout(context.Background(), 5*time.Second)
	defer stop()
	for _, r := range runtimes {
		if r.ctx.Err() == nil {
			r.cancel()
			cleanup.Go(r.close)
		}
	}
	cancel()
	finished := make(chan struct{})
	go func() { cleanup.Wait(); close(finished) }()

	select {
	case <-finished:
	case <-shutdown.Done():
		log.Print("CLI startup cleanup exceeded shared shutdown budget")
	}
}

func readyInstallation(found herdr.Installation) error {
	if found.Installed() {
		return nil
	}
	if found.Error != "" {
		return errors.New(found.Error)
	}
	return herdr.ErrNotInstalled
}

func baseline(ctx context.Context, binary string) error {
	run := func(args ...string) ([]byte, error) {
		timeout, cancel := context.WithTimeout(ctx, 5*time.Second)
		defer cancel()
		out, err := exec.CommandContext(timeout, binary, args...).Output()
		if err != nil {
			return nil, fmt.Errorf("Herdr CLI %v: %w", args, err)
		}
		return out, nil
	}
	version, err := run("--version")
	if err != nil {
		return err
	}
	schema, err := run("api", "schema", "--json")
	if err != nil {
		return err
	}
	if !json.Valid(schema) {
		return fmt.Errorf("Herdr CLI returned an invalid API schema")
	}
	log.Printf("Herdr CLI %s schema_sha256=%x", version, sha256.Sum256(schema))
	return nil
}

// cursorStyle is the plugin's cursor for a persisted shape name.
func cursorStyle(name string) terminal.CursorStyle {
	switch name {
	case "bar":
		return terminal.CursorBar
	case "underline":
		return terminal.CursorUnderline
	}
	return terminal.CursorBlock
}

// windowMaterial is the behind-window material of Herdr's windows: the
// sidebar's, unless the user asks for less transparency or more contrast,
// where the windows paint their own opaque surfaces.
func windowMaterial() mygo.Vibrancy {
	preferences := mygo.Theme.Preferences()
	if runtime.GOOS != "darwin" || preferences.ReduceTransparency || preferences.HighContrast {
		return mygo.VibrancyNone
	}
	return mygo.VibrancySidebar
}
