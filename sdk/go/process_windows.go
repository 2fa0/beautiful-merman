package mermaid

import (
	"os/exec"
	"syscall"
)

func init() {
	configureCommand = func(cmd *exec.Cmd) { cmd.SysProcAttr = &syscall.SysProcAttr{HideWindow: true} }
}
