package main

import (
	"context"
	"log"
	"os"
	"sync/atomic"
	"time"

	"github.com/Maidang1/hergo/internal/app"
	"github.com/Maidang1/hergo/internal/herdr"
	"github.com/Maidang1/hergo/internal/session"
	"github.com/Maidang1/hergo/internal/sidebarinfo"
	"github.com/Maidang1/hergo/internal/terminalhost"
)

type workspaceRuntime struct {
	ctx              context.Context
	cancel           context.CancelFunc
	machine          herdr.Machine
	app              *app.App
	post             func(func())
	session          *session.Session
	host             *terminalhost.Host
	sidebar          *sidebarinfo.Collector
	front            atomic.Bool
	pendingWorkspace string
}

func newWorkspaceRuntime(ctx context.Context, machine herdr.Machine) *workspaceRuntime {
	ctx, cancel := context.WithCancel(ctx)
	r := &workspaceRuntime{ctx: ctx, cancel: cancel, machine: machine, app: app.New()}
	r.app.Update(session.PublishedSnapshot{State: session.Connecting, Stale: true})
	return r
}

func (r *workspaceRuntime) start(publish func(session.PublishedSnapshot)) {
	var pending atomic.Bool
	var schedule func()
	schedule = func() {
		if r.ctx.Err() != nil || !pending.CompareAndSwap(false, true) {
			return
		}
		r.post(func() {
			value := r.session.Latest()
			publish(value)
			pending.Store(false)
			if r.session.Latest() != value {
				schedule()
			}
		})
	}
	r.session.Start(r.ctx, schedule)
}

func (r *workspaceRuntime) close() {
	ctx, cancel := context.WithTimeout(context.Background(), 5*time.Second)
	defer cancel()
	if r.host != nil {
		if err := r.host.Close(ctx); err != nil {
			log.Printf("terminal shutdown: %v", err)
		}
	}
	if r.session != nil {
		if err := r.session.Close(ctx); err != nil {
			log.Printf("session shutdown: %v", err)
		}
	}
	if r.sidebar != nil {
		if err := r.sidebar.Close(ctx); err != nil {
			log.Printf("sidebar shutdown: %v", err)
		}
	}
}

func startLocalWorkspace(ctx context.Context, target herdr.Target, socket string, install *installationWatch) error {
	found := install.Refresh(ctx)
	if found.Path == "" {
		return herdr.ErrNotInstalled
	}
	if err := herdr.EnsureServer(ctx, herdr.ServerOptions{
		Binary: found.Path, Target: target,
		Start: herdr.OwnsDefaultServer(socket, os.Getenv("HERDR_SOCKET_PATH"), os.Getenv("HERDR_SESSION")),
	}); err != nil {
		return err
	}
	return baseline(ctx, found.Path)
}
