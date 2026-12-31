package mermaid

import (
	"bufio"
	"bytes"
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"os"
	"os/exec"
	"path/filepath"
	"testing"
	"time"
)

func TestMain(m *testing.M) {
	if os.Getenv("MERMAID_TEST_CHILD") == "yes" && os.Args[1] == "--worker" {
		in := bufio.NewScanner(os.Stdin)
		var pending uint64
		for in.Scan() {
			var r struct {
				ID, Cancel uint64
				Code       string
			}
			if json.Unmarshal(in.Bytes(), &r) != nil {
				os.Exit(2)
			}
			switch r.Code {
			case "crash":
				os.Exit(1)
			case "stall":
				time.Sleep(time.Minute)
			case "wait":
				continue
			case "late":
				pending = r.ID
				continue
			case "wrong":
				r.ID++
			}
			if r.Cancel != 0 {
				if pending != 0 {
					// A worker that finishes rendering before processing the cancel
					// frame and treats that frame as a separate invalid request.
					fmt.Printf("{\"id\":%d,\"ok\":true,\"svg\":\"<svg/>\",\"width\":10,\"height\":20}\n", pending)
					fmt.Println(`{"ok":false,"error":"invalid request"}`)
					pending = 0
					continue
				}
				fmt.Printf("{\"id\":%d,\"ok\":false,\"errorCode\":\"render_cancelled\"}\n", r.Cancel)
				continue
			}
			fmt.Printf("{\"id\":%d,\"ok\":true,\"dataUri\":\"data:image/svg+xml;base64,PHN2Zy8+\",\"width\":10,\"height\":20}\n", r.ID)
		}
		os.Exit(0)
	}
	os.Exit(m.Run())
}

func fake(t *testing.T) *Client {
	t.Helper()
	t.Setenv("MERMAID_TEST_CHILD", "yes")
	p, err := os.Executable()
	if err != nil {
		t.Fatal(err)
	}
	c, err := New(Config{Path: p, CacheSize: 1, Timeout: 3 * time.Second})
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { c.Close() })
	return c
}

func TestRecoveryAndCancellation(t *testing.T) {
	c := fake(t)
	for _, code := range []string{"wrong", "crash", "wait", "late", "stall"} {
		ctx, cancel := context.WithTimeout(context.Background(), 500*time.Millisecond)
		_, err := c.Render(ctx, code, Options{})
		cancel()
		if err == nil {
			t.Fatal(code)
		}
		if (code == "stall" || code == "wait" || code == "late") && !errors.Is(err, context.DeadlineExceeded) {
			t.Fatal(err)
		}
		r, err := c.Render(context.Background(), "next"+code, Options{})
		if err != nil || string(r.SVG) != "<svg/>" {
			t.Fatal(code, err)
		}
	}
	c.Close()
	if _, err := c.Render(context.Background(), "a", Options{}); !errors.Is(err, ErrClosed) {
		t.Fatal(err)
	}
}

func TestMergeAndCache(t *testing.T) {
	c := fake(t)
	c.slot <- struct{}{}
	ctx, cancel := context.WithCancel(context.Background())
	defer cancel()
	errs := make(chan error, 2)
	for _, parent := range []context.Context{ctx, context.Background()} {
		go func() { _, err := c.Render(parent, "a", Options{}); errs <- err }()
	}
	deadline := time.Now().Add(time.Second)
	for {
		c.mu.Lock()
		f := c.active[key{"a", Options{}}]
		ready := f != nil && f.waiters == 2
		c.mu.Unlock()
		if ready || time.Now().After(deadline) {
			break
		}
		time.Sleep(time.Millisecond)
	}
	cancel()
	err := <-errs
	<-c.slot
	if !errors.Is(err, context.Canceled) {
		t.Fatal(err)
	}
	if err := <-errs; err != nil {
		t.Fatal(err)
	}
	get := func(code string) Result {
		r, err := c.Render(context.Background(), code, Options{})
		if err != nil {
			t.Fatal(err)
		}
		return r
	}
	get("a").SVG[0] = '?'
	if string(get("a").SVG) != "<svg/>" || c.worker.id != 1 {
		t.Fatal("cache")
	}
	get("b")
	get("a")
	if c.worker.id != 3 {
		t.Fatal("eviction")
	}
}

func TestExpiredFlightIsNotReusedDuringWorkerCleanup(t *testing.T) {
	c := fake(t)
	k := key{Code: "repeat"}
	expired, cancel := context.WithDeadline(context.Background(), time.Now().Add(-time.Second))
	defer cancel()
	c.active[k] = &flight{ctx: expired, cancel: cancel, done: make(chan struct{})}
	r, err := c.Render(context.Background(), k.Code, k.Options)
	if err != nil || string(r.SVG) != "<svg/>" {
		t.Fatalf("retry joined the expired flight: %v", err)
	}
}

func TestWaitBudgetIncludesCleanupAndQueue(t *testing.T) {
	c := fake(t)
	c.config.Timeout = 100 * time.Millisecond
	k := key{Code: "pending"}
	shared, cancel := context.WithCancel(context.Background())
	defer cancel()
	c.active[k] = &flight{ctx: shared, cancel: cancel, done: make(chan struct{})}
	parent, stop := context.WithTimeout(context.Background(), 2*time.Second)
	defer stop()
	_, err := c.Render(parent, k.Code, k.Options)
	if !errors.Is(err, context.DeadlineExceeded) || parent.Err() != nil || shared.Err() == nil {
		t.Fatalf("caller=%v parent=%v shared=%v", err, parent.Err(), shared.Err())
	}
}

func TestMergedErrorsAreIndependent(t *testing.T) {
	c := fake(t)
	k := key{Code: "broken"}
	shared, cancel := context.WithCancel(context.Background())
	defer cancel()
	f := &flight{ctx: shared, cancel: cancel, done: make(chan struct{}), err: &RenderError{Code: "broken"}}
	close(f.done)
	c.active[k] = f
	_, first := c.Render(context.Background(), k.Code, k.Options)
	_, second := c.Render(context.Background(), k.Code, k.Options)
	if first == nil || second == nil || first == second {
		t.Fatal("callers shared a mutable diagnostic")
	}
}

func TestInvalidUTF8IsNotSilentlyReplaced(t *testing.T) {
	c := fake(t)
	for _, k := range []key{{Code: "A\xff"}, {Code: "A", Options: Options{Font: "\xff"}}} {
		_, err := c.Render(context.Background(), k.Code, k.Options)
		var re *RenderError
		if !errors.As(err, &re) || re.Code != "invalid_json" {
			t.Fatalf("unexpected error %v", err)
		}
	}
}

func TestWorkerDiscovery(t *testing.T) {
	dir := t.TempDir()
	makeBin := func(name string) string {
		p := filepath.Join(dir, name)
		if err := os.WriteFile(p, []byte("#!/bin/sh\n"), 0o755); err != nil {
			t.Fatal(err)
		}
		return p
	}
	newBin := makeBin("beautiful-merman-worker")
	oldBin := makeBin("nsh-mermaid-worker")
	oldCLI := makeBin("nsh-mermaid-cli")

	t.Run("prefers new env var over legacy", func(t *testing.T) {
		t.Setenv(envWorker, newBin)
		t.Setenv(legacyEnvWorker, oldBin)
		got, err := discover("")
		if err != nil || got != newBin {
			t.Fatalf("got %q, %v; want %q", got, err, newBin)
		}
	})

	t.Run("falls back to legacy env var", func(t *testing.T) {
		t.Setenv(envWorker, "")
		t.Setenv(legacyEnvWorker, oldBin)
		got, err := discover("")
		if err != nil || got != oldBin {
			t.Fatalf("got %q, %v; want %q", got, err, oldBin)
		}
	})

	t.Run("explicit invalid path errors without fallback", func(t *testing.T) {
		t.Setenv(envWorker, newBin)
		t.Setenv(legacyEnvWorker, oldBin)
		if _, err := discover(filepath.Join(dir, "missing")); err == nil {
			t.Fatal("expected error for invalid explicit path")
		}
		t.Setenv(envWorker, filepath.Join(dir, "missing"))
		if _, err := discover(""); err == nil {
			t.Fatal("expected error for invalid BEAUTIFUL_MERMAN_WORKER")
		}
	})

	t.Run("prefers new names then legacy names in same dir", func(t *testing.T) {
		available := map[string]bool{
			oldCLI: true,
			oldBin: true,
		}
		look := func(candidate string) (string, error) {
			if available[candidate] {
				return candidate, nil
			}
			return "", exec.ErrNotFound
		}
		got, err := discoverIn([]string{dir}, "darwin", look)
		if err != nil || got != oldBin {
			t.Fatalf("got %q, %v; want %q", got, err, oldBin)
		}
		delete(available, oldBin)
		got, err = discoverIn([]string{dir}, "darwin", look)
		if err != nil || got != oldCLI {
			t.Fatalf("got %q, %v; want %q", got, err, oldCLI)
		}
		newCLI := filepath.Join(dir, "bmerman")
		available[newCLI] = true
		got, err = discoverIn([]string{dir}, "darwin", look)
		if err != nil || got != newCLI {
			t.Fatalf("got %q, %v; want %q", got, err, newCLI)
		}
		available[newBin] = true
		got, err = discoverIn([]string{dir}, "darwin", look)
		if err != nil || got != newBin {
			t.Fatalf("got %q, %v; want %q", got, err, newBin)
		}
	})

	t.Run("windows appends exe extension", func(t *testing.T) {
		want := filepath.Join(dir, "beautiful-merman-worker.exe")
		look := func(candidate string) (string, error) {
			if candidate == want {
				return candidate, nil
			}
			return "", exec.ErrNotFound
		}
		got, err := discoverIn([]string{dir}, "windows", look)
		if err != nil || got != want {
			t.Fatalf("got %q, %v; want %q", got, err, want)
		}
	})
}

func TestWorker(t *testing.T) {
	if os.Getenv(envWorker) == "" && os.Getenv(legacyEnvWorker) == "" {
		t.Skip("set BEAUTIFUL_MERMAN_WORKER or NSH_MERMAID_WORKER")
	}
	c, err := New(Config{})
	if err != nil {
		t.Fatal(err)
	}
	defer c.Close()
	for _, theme := range []string{"github-light", "github-dark"} {
		for _, code := range []string{"flowchart LR\nA[输入] -.-> B[输出]", "sequenceDiagram\nAlice->>Bob: Hello", "classDiagram\nCat <|-- Tiger"} {
			result, err := c.Render(context.Background(), code, Options{SVGProfile: "native", Theme: theme, Transparent: true})
			if err != nil || !bytes.Contains(result.SVG, []byte("<svg")) {
				t.Fatal(err)
			}
		}
	}
	_, err = c.Render(context.Background(), "graph TD;A-->B", Options{Theme: "invalid-theme"})
	var re *RenderError
	if !errors.As(err, &re) || re.Code != "unknown_theme" {
		t.Fatal(err)
	}
}
