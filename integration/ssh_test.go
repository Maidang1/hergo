//go:build integration

package integration

import (
	"context"
	"encoding/json"
	"os"
	"strings"
	"testing"
	"time"

	"github.com/Maidang1/hergo/internal/endpoint"
	"github.com/Maidang1/hergo/internal/herdr"
	"github.com/Maidang1/hergo/internal/session"
)

func TestSSHWorkspaceRoundTrip(t *testing.T) {
	host := os.Getenv("HERGO_TEST_SSH")
	name := os.Getenv("HERGO_TEST_SSH_SESSION")
	if host == "" || name == "" {
		t.Skip("set HERGO_TEST_SSH and HERGO_TEST_SSH_SESSION to a disposable SSH session")
	}
	ctx, cancel := context.WithTimeout(context.Background(), 35*time.Second)
	defer cancel()
	target, err := herdr.OpenSSH(ctx, herdr.Machine{Target: host, Session: name, Enabled: true})
	if err != nil {
		t.Fatal(err)
	}
	surface := endpoint.NewRemoteSurface(target.DialSurface)
	if err := surface.Start(ctx); err != nil {
		t.Fatal(err)
	}
	defer surface.Close()
	var result json.RawMessage
	if err := herdr.Call(ctx, target, "session.snapshot", nil, &result); err != nil {
		t.Fatal(err)
	}
	snapshot, err := session.DecodeSnapshot(result)
	if err != nil {
		t.Fatal(err)
	}
	workspace := snapshot.Metadata().FocusedWorkspaceID
	subscription, err := herdr.Subscribe(ctx, target, []herdr.Subscription{{Type: "tab.created"}})
	if err != nil {
		t.Fatal(err)
	}
	defer subscription.Close()
	var created struct {
		Tab struct {
			ID string `json:"tab_id"`
		} `json:"tab"`
	}
	if err := herdr.Call(ctx, target, "tab.create", map[string]any{"workspace_id": workspace}, &created); err != nil {
		t.Fatal(err)
	}
	tab := created.Tab.ID
	if tab == "" {
		t.Fatal("remote tab.create returned an empty tab ID")
	}
	defer func() {
		if err := herdr.Call(ctx, target, "tab.close", map[string]string{"tab_id": tab}, nil); err != nil {
			t.Errorf("close test tab: %v", err)
		}
	}()
	if event, err := subscription.Next(); err != nil || event.Name != "tab_created" && event.Name != "tab.created" {
		t.Fatalf("remote tab subscription: %+v, %v", event, err)
	}
	waitSSHSurface(t, ctx, surface, func(state endpoint.State) bool { return state.Snapshot != nil })
	if err := surface.SetSurfaceActive(ctx, true); err != nil {
		t.Fatal(err)
	}
	if err := surface.FocusTab(ctx, tab); err != nil {
		t.Fatal(err)
	}
	active := waitSSHSurface(t, ctx, surface, func(state endpoint.State) bool {
		return state.Surface != nil && state.SurfaceSnapshot != nil && state.SurfaceSnapshot.FocusedTabID == tab && state.SurfaceSnapshot.FocusedPaneID != ""
	})
	text, err := endpoint.TextEvent("printf '\\110ERGO_SSH_ROUNDTRIP\\n'", true)
	if err != nil {
		t.Fatal(err)
	}
	enter, err := endpoint.KeyEvent(1, 0, 0, 0, false)
	if err != nil {
		t.Fatal(err)
	}
	for _, event := range []endpoint.PaneEvent{text, enter} {
		if err := surface.SendPaneEvent(ctx, active.Snapshot.BootID, active.SurfaceSnapshot.FocusedPaneID, event, false); err != nil {
			t.Fatal(err)
		}
	}
	waitSSHSurface(t, ctx, surface, func(state endpoint.State) bool {
		var output strings.Builder
		for _, cell := range state.Surface.Frame.Cells {
			output.WriteString(cell.Symbol)
		}
		return strings.Contains(output.String(), "HERGO_SSH_ROUNDTRIP")
	})
	if err := surface.Close(); err != nil {
		t.Fatal(err)
	}
	if err := herdr.Call(ctx, target, "tab.get", map[string]string{"tab_id": tab}, nil); err != nil {
		t.Fatalf("the detached remote tab did not survive: %v", err)
	}
}

func waitSSHSurface(t *testing.T, ctx context.Context, surface *endpoint.Client, ready func(endpoint.State) bool) endpoint.State {
	t.Helper()
	ticker := time.NewTicker(20 * time.Millisecond)
	defer ticker.Stop()
	for {
		state := surface.Latest()
		if !state.Connected {
			t.Fatalf("SSH surface disconnected: %v", state.Err)
		}
		if ready(state) {
			return state
		}
		select {
		case <-ctx.Done():
			t.Fatalf("waiting for SSH surface: %v", ctx.Err())
		case <-ticker.C:
		}
	}
}
