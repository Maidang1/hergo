package ui

import (
	"fmt"
	"strings"

	"github.com/Maidang1/hergo/internal/design"
	"github.com/Maidang1/hergo/internal/herdr"
	native "github.com/egoist/mygo/ui"
)

type machineSettings struct {
	loaded, busy, focusTarget                     bool
	loadGeneration                                uint64
	loadError                                     string
	catalog                                       herdr.MachineCatalog
	id, target, label, addLabel, session, message string
}

func (w *Window) loadMachines() {
	if !w.settings.machines.busy {
		w.reloadMachines(nil)
	}
}

func (w *Window) LoadMachineCatalog() { w.loadMachines() }

func (w *Window) reloadMachines(done func(herdr.MachineCatalog)) {
	s := &w.settings.machines
	s.loaded = true
	s.busy = true
	s.loadError = ""
	s.loadGeneration++
	generation := s.loadGeneration
	if w.hooks.Machines == nil {
		s.busy = false
		s.loadError = "Machine management is unavailable."
		return
	}
	w.hooks.Machines(func(catalog herdr.MachineCatalog, err error) {
		if generation != s.loadGeneration {
			return
		}
		s.busy = false
		if err != nil {
			s.loadError = err.Error()
			return
		}
		s.catalog = catalog
		if w.hooks.MachineCatalogChanged != nil {
			w.hooks.MachineCatalogChanged(catalog.Machines)
		}
		for _, machine := range catalog.Machines {
			if w.machine.ID != "" && machine.ID == w.machine.ID {
				w.machine.Label = machine.Label
			}
		}
		if done != nil {
			done(catalog)
		}
	})
}
func (w *Window) machineCommand(command herdr.MachineCommand) {
	s := &w.settings.machines
	if w.hooks.MachineCommand == nil {
		return
	}
	generation := w.machineGeneration
	var saved map[string]bool
	if command.Action == "add" {
		saved = make(map[string]bool, len(s.catalog.Machines))
		for _, machine := range s.catalog.Machines {
			saved[machine.ID] = true
		}
	}
	if err := w.hooks.MachineCommand(command, func(code int) {
		if code != 0 {
			s.message = "Herdr could not finish the command. See the terminal output."
			return
		}
		s.message = ""
		w.reloadMachines(func(catalog herdr.MachineCatalog) {
			switch command.Action {
			case "add":
				if generation != w.machineGeneration {
					return
				}
				var added herdr.Machine
				for _, machine := range catalog.Machines {
					if !saved[machine.ID] && machine.Enabled && machine.Target == strings.TrimSpace(command.Value) &&
						fallback(machine.Session, "default") == fallback(command.Session, "default") &&
						(strings.TrimSpace(command.Label) == "" || machine.Label == strings.TrimSpace(command.Label)) {
						if added.ID != "" {
							added = herdr.Machine{}
							break
						}
						added = machine
					}
				}
				if added.ID != "" && w.hooks.SelectMachine != nil {
					s.target, s.addLabel, s.session = "", "", ""
					w.hooks.SelectMachine(added)
				} else {
					s.message = "Choose the saved machine from the main window."
				}
			case "disable", "remove":
				if command.ID == w.machine.ID && w.hooks.SelectMachine != nil {
					w.hooks.SelectMachine(herdr.Machine{})
				}
			case "reconnect":
				if generation == w.machineGeneration && command.ID == w.machine.ID && w.retry != nil {
					w.retry()
				}
			}
		})
	}); err != nil {
		s.message = err.Error()
		return
	}
	s.message = "Review Herdr's prompts in the main window."
}
func (w *Window) settingsMachines(c *native.Context, p design.Palette) {
	s := &w.settings.machines
	if !s.loaded {
		w.loadMachines()
	}
	w.settingsSection(c, "settings-remote-open", "Add SSH Machine", "Herdr handles installation and authentication in the main window.", p, func(g *settingsGroup) {
		g.row("SSH target", "Use an SSH config host, user@host, or ssh:// URL.", func() {
			field := native.TextInput(c.Key("machine-target"), &s.target).Label("SSH target").Width(210)
			if s.focusTarget {
				field.Focus()
				s.focusTarget = false
			}
		})
		g.row("Display name", "Optional.", func() {
			native.TextInput(c.Key("machine-add-label"), &s.addLabel).Label("Machine display name").Width(210)
		})
		g.row("Remote session", "Leave empty for the default session.", func() { native.TextInput(c.Key("machine-session"), &s.session).Label("Remote session name").Width(210) })
		g.row("Connection", "Review prompts in the main window.", func() {
			if native.Button(c, "Add machine…").Disabled(strings.TrimSpace(s.target) == "" || s.busy || w.hooks.MachineCommand == nil).Clicked() {
				w.machineCommand(herdr.MachineCommand{Action: "add", Value: s.target, Label: s.addLabel, Session: fallback(strings.TrimSpace(s.session), "default")})
			}
		})
	})
	w.settingsSection(c, "settings-machines", "Saved machines", "Open a saved machine to use its workspaces in the main window.", p, func(g *settingsGroup) {
		g.row("Machines and status", "Reads local saved profiles. Check status connects through SSH without prompting for authentication.", func() {
			if native.Button(c, "Refresh").Disabled(s.busy).Clicked() {
				w.loadMachines()
			}
			if native.Button(c, "Check status…").Disabled(w.hooks.MachineCommand == nil).Clicked() {
				w.machineCommand(herdr.MachineCommand{Action: "status"})
			}
		})
		for _, entry := range s.catalog.Machines {
			machine := entry
			status := ""
			if !machine.Enabled {
				status = " · Disabled"
			}
			g.row(fallback(machine.Label, machine.ID), machine.Target+" · "+fallback(machine.Session, "default")+status, func() {
				if native.Button(c.Key("machine-open:"+machine.ID), "Connect").Disabled(w.hooks.SelectMachine == nil || !machine.Enabled).Clicked() {
					w.hooks.SelectMachine(machine)
				}
				action, label := "enable", "Enable"
				if machine.Enabled {
					action, label = "disable", "Disable"
				}
				if native.Button(c.Key("machine-enable:"+machine.ID), label).Disabled(w.hooks.MachineCommand == nil).Clicked() {
					w.machineCommand(herdr.MachineCommand{Action: action, ID: machine.ID})
				}
			})
			g.row("Profile actions", machine.ID, func() {
				if native.Button(c.Key("machine-rename:"+machine.ID), "Rename…").Disabled(w.hooks.MachineCommand == nil).Clicked() {
					s.id = machine.ID
					s.label = machine.Label
				}
				if native.Button(c.Key("machine-reconnect:"+machine.ID), "Reconnect…").Disabled(w.hooks.MachineCommand == nil).Clicked() {
					w.machineCommand(herdr.MachineCommand{Action: "reconnect", ID: machine.ID})
				}
				if native.Button(c.Key("machine-terminal:"+machine.ID), "Open in Terminal…").Disabled(w.hooks.MachineCommand == nil || !machine.Enabled).Clicked() {
					w.machineCommand(herdr.MachineCommand{Action: "open", Value: machine.Target, Session: machine.Session})
				}
				if native.Button(c.Key("machine-remove:"+machine.ID), "Remove…").Disabled(w.hooks.MachineCommand == nil).Clicked() {
					w.machineCommand(herdr.MachineCommand{Action: "remove", ID: machine.ID})
				}
			})
		}
		if len(s.catalog.Machines) == 0 {
			g.row("No saved machines", "Add an SSH target above.", func() {})
		}
		if s.catalog.StatusError != "" {
			g.block(func() { native.Text(c, s.catalog.StatusError).TextColor(p.Secondary) })
		}
		g.row("Rename profile", "Select Rename on a profile, then edit its label here.", func() {
			native.TextInput(c.Key("machine-label"), &s.label).Label("New machine label").Width(140)
			if native.Button(c, "Save name").Disabled(s.id == "" || s.label == "" || w.hooks.MachineCommand == nil).Clicked() {
				w.machineCommand(herdr.MachineCommand{Action: "rename", ID: s.id, Value: s.label})
			}
		})
	})
	w.settingsSection(c, "settings-local-sessions", "Local sessions", "Opens Herdr's interactive client. Existing native terminal attachments remain owned by this window; close the command surface to return.", p, func(g *settingsGroup) {
		if len(s.catalog.Sessions) == 0 {
			g.row("No sessions reported", "", func() {})
		}
		for _, entry := range s.catalog.Sessions {
			e := entry
			g.row(e.Name, fmt.Sprintf("Running: %t · Default: %t", e.Running, e.Default), func() {
				if native.Button(c.Key("session-open:"+e.Name), "Open…").Disabled(w.hooks.MachineCommand == nil).Clicked() {
					w.machineCommand(herdr.MachineCommand{Action: "session", Value: e.Name})
				}
			})
		}
	})
	if s.busy {
		native.Text(c, "Reading machines and sessions…").TextColor(p.Secondary)
	}
	if s.loadError != "" {
		native.Text(c, s.loadError).FontSize(12).TextColor(p.Danger)
	}
	if s.message != "" {
		native.Text(c, s.message).FontSize(12).TextColor(p.Secondary)
	}
}
