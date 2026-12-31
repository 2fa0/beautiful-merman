package mermaidmygo

import (
	"context"
	mermaid "github.com/2fa0/beautiful-merman/sdk/go"
	s "github.com/egoist/mygo/style"
	"github.com/egoist/mygo/ui"
	"github.com/egoist/mygo/ui/markdown"
	"os"
	"testing"
	"time"
)

func TestRasterLimits(t *testing.T) {
	for _, scale := range []float32{1, 2, 3, 5} {
		w, h, g := sizes(1000, 3000, 4, scale)
		if max(w, h)*scale >= 4096 || w*g < 3119 || h*g < 9359 {
			t.Fatal(w, h, g)
		}
	}
}

type sample struct{}

func (sample) Render(context.Context, string, mermaid.Options) (mermaid.Result, error) {
	return mermaid.Result{SVG: []byte(`<svg xmlns="http://www.w3.org/2000/svg" width="760" height="300" viewBox="0 0 760 300"><rect width="760" height="300" fill="#0044ff"/></svg>`), Width: 760, Height: 300}, nil
}

func TestMarkdownPixels(t *testing.T) {
	a := New(sample{})
	var controls Controls
	a.Toolbar = func(c Controls) { controls = c; defaultToolbar(c) }
	a.OnError = func(err error) { t.Error(err) }
	tt := ui.NewTester(func() {
		markdown.View("```mermaid\nflowchart LR\nA-->B\n```", &markdown.Options{Code: map[string]func(*markdown.CodeBlockView){"mermaid": a.CodeBlock}}).Style(s.Width(s.Fill))
	}, 900, 600)
	defer tt.Close()
	deadline := time.Now().Add(3 * time.Second)
	for controls.SetZoom == nil && time.Now().Before(deadline) {
		tt.Frame()
		time.Sleep(time.Millisecond)
	}
	if controls.SetZoom == nil {
		t.Fatal("diagram not mounted")
	}
	tt.SetScale(2)
	for _, z := range []float32{1, 1.25, 2, 4} {
		controls.SetZoom(z)
		tt.Frame()
		img := tt.Image()
		count := 0
		for i := 0; i < len(img.Pix); i += 4 {
			if img.Pix[i] < 60 && img.Pix[i+2] > 200 {
				count++
			}
		}
		if count < 1000 {
			t.Fatalf("blank at %v", z)
		}
	}
}
func TestWorkerSVG(t *testing.T) {
	if os.Getenv("BEAUTIFUL_MERMAN_WORKER") == "" && os.Getenv("NSH_MERMAID_WORKER") == "" {
		t.Skip("set BEAUTIFUL_MERMAN_WORKER or NSH_MERMAID_WORKER")
	}
	c, err := mermaid.New(mermaid.Config{})
	if err != nil {
		t.Fatal(err)
	}
	defer c.Close()
	for _, dark := range []bool{true, false} {
		r, err := c.Render(context.Background(), "flowchart LR\nA[输入]-->B[输出]", New(c).Options(dark))
		if err != nil {
			t.Fatal(err)
		}
		svg, err := ui.ParseSVG(r.SVG)
		if err != nil {
			t.Fatal(err)
		}
		tt := ui.NewTester(func() {
			ui.Box().Style(s.Width(s.Fill), s.Height(s.Fill), s.Background(s.RGB(0, 255, 0))).Children(func() {
				ui.Image(svg).Fit(ui.Contain).Style(s.Width(r.Width), s.Height(r.Height))
			})
		}, 800, 400)
		tt.Frame()
		image := tt.Image()
		visible := 0
		for i := 0; i < len(image.Pix); i += 4 {
			if image.Pix[i+1] < 230 {
				visible++
			}
		}
		tt.Close()
		if visible < 100 {
			t.Fatalf("empty worker diagram, dark=%t", dark)
		}
	}
}

type pending struct{ started chan context.Context }

func (p pending) Render(ctx context.Context, _ string, _ mermaid.Options) (mermaid.Result, error) {
	p.started <- ctx
	<-ctx.Done()
	return mermaid.Result{}, ctx.Err()
}
func TestUnmountCancels(t *testing.T) {
	p := pending{make(chan context.Context, 1)}
	a := New(p)
	tt := ui.NewTester(func() {
		markdown.View("```mermaid\ngraph TD;A-->B\n```", &markdown.Options{Code: map[string]func(*markdown.CodeBlockView){"mermaid": a.CodeBlock}})
	}, 600, 300)
	tt.Frame()
	select {
	case ctx := <-p.started:
		tt.Close()
		select {
		case <-ctx.Done():
		case <-time.After(time.Second):
			t.Fatal("render still active")
		}
	case <-time.After(time.Second):
		tt.Close()
		t.Fatal("render did not start")
	}
}
