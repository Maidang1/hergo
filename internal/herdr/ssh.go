package herdr

import (
	"bufio"
	"bytes"
	"context"
	"errors"
	"fmt"
	"io"
	"net"
	"os/exec"
	"strings"
	"sync"
	"time"
)

const sshReady = "hergo-ssh-ready:1"

// Discovery runs once per connection attempt. Keep the bridge commands and
// binary discovery here because they are internal to Herdr's SSH transport.
const discoverHerdr = `
case "$(uname -s)" in
  Linux|Darwin) ;;
  *) printf "Hergo native SSH requires a Linux or macOS host\n" >&2; exit 1 ;;
esac
for path in "$(command -v herdr)" "$HOME/.local/bin/herdr" /opt/homebrew/bin/herdr /usr/local/bin/herdr /home/linuxbrew/.linuxbrew/bin/herdr "$HOME/.local/share/mise/shims/herdr" "$HOME/.nix-profile/bin/herdr" "/etc/profiles/per-user/${USER:-}/bin/herdr" /nix/var/nix/profiles/default/bin/herdr /run/current-system/sw/bin/herdr; do
  case "$path" in /*) ;; *) continue ;; esac
  if [ -x "$path" ] && [ "$("$path" remote-api-bridge --check 2>/dev/null)" = herdr-api-bridge-v1 ]; then
    printf "\n%s\n%s\n" hergo-ssh-ready:1 "$path"
    exit 0
  fi
done
printf "Compatible Herdr executable was not found on the SSH host\n" >&2
exit 1
`

type sshConnection struct {
	ctx     context.Context
	binary  string
	target  string
	session string
	herdr   string
}

func OpenSSH(ctx context.Context, machine Machine) (Target, error) {
	destination := strings.TrimSpace(machine.Target)
	if destination == "" || strings.HasPrefix(destination, "-") || strings.ContainsAny(destination, "\x00\r\n\t ") {
		return Target{}, errors.New("enter an SSH host alias, user@host, or ssh:// URL")
	}
	name := machine.Session
	if name == "" {
		name = "default"
	}
	if !sessionName.MatchString(name) || name == "." || name == ".." {
		return Target{}, errors.New("invalid remote Herdr session name")
	}
	binary, err := exec.LookPath("ssh")
	if err != nil {
		return Target{}, errors.New("OpenSSH was not found. Install the OpenSSH client and try again")
	}
	s := &sshConnection{ctx: ctx, binary: binary, target: destination, session: name}
	probe, cancel := context.WithTimeout(ctx, 20*time.Second)
	defer cancel()
	cmd := s.command(probe, discoverHerdr)
	var stdout, stderr sshOutput
	cmd.Stdout, cmd.Stderr = &stdout, &stderr
	if err := cmd.Run(); err != nil {
		if probe.Err() != nil {
			return Target{}, probe.Err()
		}
		return Target{}, sshFailure(err, stderr.String())
	}
	reader := bufio.NewReader(bytes.NewReader(stdout.data))
	if err := readSSHMarker(reader); err != nil {
		return Target{}, fmt.Errorf("discover remote Herdr: %w", err)
	}
	path, err := reader.ReadString('\n')
	path = strings.TrimSuffix(strings.TrimSuffix(path, "\n"), "\r")
	if err != nil || !strings.HasPrefix(path, "/") || strings.ContainsAny(path, "\x00\r\n") {
		return Target{}, errors.New("SSH host returned an invalid Herdr executable path")
	}
	s.herdr = path
	return Target{remote: s}, nil
}

func (s *sshConnection) command(ctx context.Context, script string) *exec.Cmd {
	cmd := exec.CommandContext(ctx, s.binary,
		"-T", "-a", "-o", "BatchMode=yes", "-o", "StrictHostKeyChecking=yes",
		"-o", "RemoteCommand=none", "-o", "ClearAllForwardings=yes", "-o", "ConnectTimeout=8",
		"-o", "ServerAliveInterval=10", "-o", "ServerAliveCountMax=2",
		"--", s.target, "sh -c "+quotePOSIX(script))
	cmd.WaitDelay = time.Second
	configureSSHProcess(cmd)
	return cmd
}

func quotePOSIX(value string) string {
	return "'" + strings.ReplaceAll(value, "'", "'\"'\"'") + "'"
}

func (s *sshConnection) dial(ctx context.Context, bridge string) (net.Conn, error) {
	if err := ctx.Err(); err != nil {
		return nil, err
	}
	// The caller's dial deadline only owns the handshake. The machine context
	// owns the child after a successful dial, including long-lived subscriptions.
	child, cancel := context.WithCancel(s.ctx)
	stop := context.AfterFunc(ctx, cancel)
	script := "unset HERDR_SOCKET_PATH HERDR_SESSION\n" +
		"printf '\\n%s\\n' " + sshReady + "\n" +
		"exec " + quotePOSIX(s.herdr) + " --session " + quotePOSIX(s.session) + " " + bridge
	cmd := s.command(child, script)
	stdout, err := cmd.StdoutPipe()
	if err != nil {
		stop()
		cancel()
		return nil, err
	}
	in, out := net.Pipe()
	cmd.Stdin = out
	var stderr sshOutput
	cmd.Stderr = &stderr
	if err := cmd.Start(); err != nil {
		stop()
		cancel()
		in.Close()
		out.Close()
		return nil, err
	}
	conn := &sshPipe{Conn: in, cancel: cancel}
	go func() {
		defer cancel()
		reader := bufio.NewReader(stdout)
		preamble := readSSHMarker(reader)
		if preamble == nil {
			_, _ = io.Copy(out, reader)
		}
		// Unblock the stdin copy in exec before waiting for the child. Close
		// the writer after saving the error so the reader sees diagnostics.
		cancel()
		out.SetReadDeadline(time.Now())
		err := cmd.Wait()
		conn.mu.Lock()
		if err != nil || stderr.String() != "" {
			conn.err = sshFailure(err, stderr.String())
		} else {
			conn.err = preamble
		}
		conn.mu.Unlock()
		out.Close()
	}()
	if !stop() {
		conn.Close()
		return nil, ctx.Err()
	}
	return conn, nil
}

type sshPipe struct {
	net.Conn
	cancel context.CancelFunc
	mu     sync.Mutex
	err    error
}

func (c *sshPipe) Read(p []byte) (int, error) {
	n, err := c.Conn.Read(p)
	return n, c.withDiagnostic(err)
}

func (c *sshPipe) Write(p []byte) (int, error) {
	n, err := c.Conn.Write(p)
	return n, c.withDiagnostic(err)
}

func (c *sshPipe) withDiagnostic(err error) error {
	if err == io.EOF || err == io.ErrClosedPipe {
		c.mu.Lock()
		defer c.mu.Unlock()
		if c.err != nil {
			return c.err
		}
	}
	return err
}

func (c *sshPipe) Close() error {
	c.cancel()
	return c.Conn.Close()
}

type sshOutput struct{ data []byte }

func (b *sshOutput) Write(p []byte) (int, error) {
	b.data = append(b.data, p[:min(len(p), 32*1024-len(b.data))]...)
	return len(p), nil
}

func (b *sshOutput) String() string { return strings.TrimSpace(string(b.data)) }

func readSSHMarker(r *bufio.Reader) error {
	for total := 0; total < 32*1024; {
		line, err := r.ReadSlice('\n')
		total += len(line)
		if err == bufio.ErrBufferFull {
			continue
		}
		if err != nil {
			return err
		}
		if strings.TrimRight(string(line), "\r\n") == sshReady {
			return nil
		}
	}
	return errors.New("SSH output exceeded the bridge preamble limit")
}

func sshFailure(err error, detail string) error {
	if detail == "" {
		return fmt.Errorf("SSH connection: %w", err)
	}
	last := strings.TrimSpace(detail)
	return fmt.Errorf("SSH connection: %.1000s", last)
}
