//go:build !windows

package herdr

import "os/exec"

func configureSSHProcess(*exec.Cmd) {}
