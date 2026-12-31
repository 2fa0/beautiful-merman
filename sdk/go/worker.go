package mermaid

import (
	"bufio"
	"context"
	"encoding/base64"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"os"
	"os/exec"
	"path/filepath"
	"runtime"
	"strings"
	"time"
	"unicode/utf8"
)

const (
	envWorker       = "BEAUTIFUL_MERMAN_WORKER"
	legacyEnvWorker = "NSH_MERMAID_WORKER"
)

var workerBaseNames = []string{
	"beautiful-merman-worker",
	"bmerman",
	"nsh-mermaid-worker",
	"nsh-mermaid-cli",
}

func workerNames(goos string) []string {
	if goos != "windows" {
		return workerBaseNames
	}
	names := make([]string, 0, len(workerBaseNames)*2)
	for _, n := range workerBaseNames {
		names = append(names, n+".exe", n)
	}
	return names
}

func discover(path string) (string, error) {
	if path == "" {
		path = os.Getenv(envWorker)
	}
	if path == "" {
		path = os.Getenv(legacyEnvWorker)
	}
	if path != "" {
		return exec.LookPath(path)
	}
	var dirs []string
	if exe, err := os.Executable(); err == nil {
		dir := filepath.Dir(exe)
		dirs = append(dirs, dir)
		if runtime.GOOS == "darwin" {
			dirs = append(dirs, filepath.Join(dir, "../Resources"), filepath.Join(dir, "../Helpers"))
		}
	}
	return discoverIn(dirs, runtime.GOOS, exec.LookPath)
}

func discoverIn(dirs []string, goos string, look func(string) (string, error)) (string, error) {
	names := workerNames(goos)
	for _, d := range dirs {
		for _, n := range names {
			if p, err := look(filepath.Join(d, n)); err == nil {
				return p, nil
			}
		}
	}
	for _, n := range names {
		if p, err := look(n); err == nil {
			return p, nil
		}
	}
	return "", fmt.Errorf("beautiful-merman-worker: %w", exec.ErrNotFound)
}

type worker struct {
	cmd *exec.Cmd
	in  io.WriteCloser
	out *bufio.Scanner
	id  uint64
}

func (w *worker) stop() {
	if w.cmd != nil {
		_ = w.cmd.Process.Kill()
		_ = w.in.Close()
		_ = w.cmd.Wait()
		w.cmd = nil
		w.out = nil
		w.in = nil
	}
}

var configureCommand = func(*exec.Cmd) {}

func (w *worker) start(path string) error {
	cmd := exec.Command(path, "--worker")
	configureCommand(cmd)
	in, err := cmd.StdinPipe()
	if err != nil {
		return err
	}
	out, err := cmd.StdoutPipe()
	if err != nil {
		in.Close()
		return err
	}
	if err = cmd.Start(); err != nil {
		in.Close()
		out.Close()
		return err
	}
	w.cmd = cmd
	w.in = in
	w.out = bufio.NewScanner(out)
	w.out.Buffer(make([]byte, 64<<10), (32<<20)+2)
	return nil
}

type response struct {
	RenderError
	ID            uint64
	OK            bool
	SVG           string
	DataURI       string
	Width, Height float32
}

func (w *worker) render(ctx context.Context, path string, k key) (Result, error) {
	// encoding/json otherwise silently replaces invalid UTF-8 with U+FFFD.
	for _, value := range []string{k.Code, k.Theme, k.SVGProfile, k.Font, k.Background, k.Foreground, k.Accent} {
		if !utf8.ValidString(value) {
			return Result{}, &RenderError{Code: "invalid_json", Message: "request contains invalid UTF-8"}
		}
	}
	w.id++
	deadline, _ := ctx.Deadline()
	req := struct {
		Options
		ID      uint64 `json:"id"`
		Code    string `json:"code"`
		Timeout int64  `json:"timeoutMs"`
		Output  string `json:"output"`
		Strict  bool   `json:"strict"`
		Version int    `json:"protocolVersion"`
	}{k.Options, w.id, k.Code, max(1, time.Until(deadline).Milliseconds()), "svg", true, 1}
	b, err := json.Marshal(req)
	if err != nil {
		return Result{}, err
	}
	if len(b) > 8<<20 {
		return Result{}, &RenderError{Code: "request_too_large", Message: "request exceeds 8 MiB"}
	}
	if err := ctx.Err(); err != nil {
		return Result{}, err
	}
	if w.cmd == nil {
		if err = w.start(path); err != nil {
			return Result{}, err
		}
	}
	// A stalled write cannot accept cancellation. Kill after a short grace
	// period even if the worker has stopped consuming stdin.
	written := make(chan struct{})
	finished := make(chan struct{})
	stopped := make(chan struct{})
	disarm := context.AfterFunc(ctx, func() {
		defer close(stopped)
		killDone := make(chan struct{})
		timer := time.AfterFunc(250*time.Millisecond, func() { defer close(killDone); _ = w.cmd.Process.Kill() })
		select {
		case <-written:
			_, _ = fmt.Fprintf(w.in, "{\"cancel\":%d}\n", w.id)
		case <-finished:
		}
		<-finished
		if !timer.Stop() {
			<-killDone
		}
	})
	var resp response
	if _, err = w.in.Write(append(b, '\n')); err == nil {
		close(written)
		if w.out.Scan() {
			err = json.Unmarshal(w.out.Bytes(), &resp)
		} else if err = w.out.Err(); err == nil {
			err = io.ErrUnexpectedEOF
		}
	}
	close(finished)
	if !disarm() {
		<-stopped
	}
	if err == nil && resp.ID != w.id {
		err = fmt.Errorf("worker response id %d, expected %d", resp.ID, w.id)
	}
	if err != nil {
		w.stop()
	}
	if ctx.Err() != nil {
		// Older workers may also reply to the unknown cancel frame. Never
		// consume that extra reply as the result of the next request.
		if resp.Code != "render_cancelled" {
			w.stop()
		}
		return Result{}, ctx.Err()
	}
	if err != nil {
		return Result{}, err
	}
	if !resp.OK {
		return Result{}, &resp.RenderError
	}
	svg := []byte(resp.SVG)
	if len(svg) == 0 {
		const prefix = "data:image/svg+xml;base64,"
		if !strings.HasPrefix(resp.DataURI, prefix) {
			return Result{}, errors.New("missing SVG response")
		}
		svg, err = base64.StdEncoding.DecodeString(resp.DataURI[len(prefix):])
		if err != nil {
			return Result{}, err
		}
	}
	if len(svg) == 0 || resp.Width <= 0 || resp.Height <= 0 {
		return Result{}, errors.New("invalid worker diagram")
	}
	return Result{svg, resp.Width, resp.Height}, nil
}
