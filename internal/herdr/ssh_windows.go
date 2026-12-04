package herdr

import (
	"os/exec"
	"syscall"

	"golang.org/x/sys/windows"
)

func configureSSHProcess(cmd *exec.Cmd) {
	cmd.SysProcAttr = &syscall.SysProcAttr{CreationFlags: windows.CREATE_NO_WINDOW}
}
