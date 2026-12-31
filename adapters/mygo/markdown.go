// Package mermaidmygo renders fenced Mermaid blocks in MyGo Markdown views.
package mermaidmygo

import (
	"context"
	"fmt"
	"math"
	"sync"

	mermaid "github.com/2fa0/beautiful-merman/sdk/go"
	s "github.com/egoist/mygo/style"
	"github.com/egoist/mygo/ui"
	"github.com/egoist/mygo/ui/markdown"
)

type Renderer interface {
	Render(context.Context, string, mermaid.Options) (mermaid.Result, error)
}

// Adapter borrows the renderer. The application owns its lifetime.
type Adapter struct {
	renderer Renderer
	Options  func(dark bool) mermaid.Options
	Toolbar  func(Controls)
	// Frame wraps the toolbar and diagram. Invoke content once inside it.
	Frame   func(content func())
	OnError func(error)

	// Reuse parsed diagrams synchronously when a view is mounted again.
	mu     sync.Mutex
	parsed map[request]*diagram
	order  []request
}

func New(renderer Renderer) *Adapter {
	return &Adapter{renderer: renderer, parsed: make(map[request]*diagram), Options: func(dark bool) mermaid.Options {
		theme := "github-light"
		if dark {
			theme = "github-dark"
		}
		return mermaid.Options{Theme: theme, Transparent: true, SVGProfile: "native"}
	}, Toolbar: defaultToolbar}
}

type request struct {
	code string
	opts mermaid.Options
}
type diagram struct {
	svg  *ui.SVG
	w, h float32
}

func (a *Adapter) cached(req request) *diagram {
	a.mu.Lock()
	defer a.mu.Unlock()
	return a.parsed[req]
}

func (a *Adapter) remember(req request, d *diagram) {
	a.mu.Lock()
	defer a.mu.Unlock()
	if a.parsed[req] != nil {
		return
	}
	if len(a.order) >= 32 {
		delete(a.parsed, a.order[0])
		a.order = a.order[1:]
	}
	a.order = append(a.order, req)
	a.parsed[req] = d
}

func (a *Adapter) show(d *diagram) {
	content := func() { a.view(d) }
	if a.Frame != nil {
		a.Frame(content)
	} else {
		content()
	}
}

// CodeBlock plugs into markdown.Options.Code["mermaid"].
func (a *Adapter) CodeBlock(b *markdown.CodeBlockView) {
	fallback := func() { markdown.DefaultCodeBlock(b) }
	ui.Show(b.Open, fallback, func() {
		ui.DynamicOn(func() request { return request{b.Code(), a.Options(ui.Current().Theme().Dark)} }, func(req request) {
			if d := a.cached(req); d != nil {
				a.show(d)
				return
			}
			win := ui.Current()
			state := ui.NewSignal[*diagram](nil)
			ctx, cancel := context.WithCancel(context.Background())
			ui.OnCleanup(cancel)
			go func() {
				result, err := a.renderer.Render(ctx, req.code, req.opts)
				if ctx.Err() != nil {
					return
				}
				var svg *ui.SVG
				if err == nil {
					svg, err = ui.ParseSVG(result.SVG)
				}
				win.Post(func() {
					if ctx.Err() != nil {
						return
					}
					if err != nil {
						if a.OnError != nil {
							a.OnError(err)
						}
						return
					}
					d := &diagram{svg, result.Width, result.Height}
					a.remember(req, d)
					state.Set(d)
				})
			}()
			ui.DynamicOn(state.Get, func(d *diagram) {
				if d == nil {
					fallback()
					return
				}
				a.show(d)
			})
		})
	})
}

type Controls struct {
	Zoom    float32
	SetZoom func(float32)
	Reset   func()
}

func defaultToolbar(c Controls) {
	ui.Row().Style(s.Width(s.Fill), s.Justify(s.End), s.Gap(6)).Children(func() {
		button := func(label string, click func()) {
			ui.ButtonBase().Label(label).Style(s.Padding(4, 8), s.Radius(5), s.Cursor(s.CursorPointer), s.Hover(s.Background(s.Palette.SurfaceHover))).Children(func() { ui.Text(label) }).OnClick(click)
		}
		button("−", func() { c.SetZoom(c.Zoom - .25) })
		button(fmt.Sprintf("%.0f%%", 100*c.Zoom), c.Reset)
		button("+", func() { c.SetZoom(c.Zoom + .25) })
	})
}

// Leave room for pixel snapping under MyGo's 4096-pixel raster ceiling.
func sizes(w, h, zoom, scale float32) (float32, float32, float32) {
	factor := min(1, 780/w) * zoom
	w, h = w*factor, h*factor
	gpu := max(1, max(w, h)*scale/4094)
	return w / gpu, h / gpu, gpu
}

func (a *Adapter) view(d *diagram) {
	win := ui.Current()
	zoom := ui.NewSignal(float32(1))
	pan := ui.NewSignal(ui.Point{})
	set := func(z float32) { zoom.Set(max(.5, min(4, z))) }
	reset := func() { set(1); pan.Set(ui.Point{}) }
	ui.Column().Style(s.Width(s.Fill), s.MinWidth(0), s.Gap(6)).Children(func() {
		if a.Toolbar != nil {
			ui.DynamicOn(zoom.Get, func(z float32) { a.Toolbar(Controls{z, set, reset}) })
		}
		ui.Box().Style(s.Width(s.Fill), s.MinWidth(0), s.Overflow(s.Clip), s.Align(s.Center), s.Justify(s.Center)).OnPinch(func(p ui.Pinch) {
			if p.Scale > 0 {
				set(zoom.Peek() * p.Scale)
			}
		}).OnScroll(func(e ui.ScrollEvent) bool {
			if e.Mods&(ui.Cmd|ui.Ctrl) == 0 || e.DY == 0 {
				return false
			}
			if e.Precise {
				set(zoom.Peek() * float32(math.Exp(-float64(e.DY)*.008)))
			} else if e.DY > 0 {
				set(zoom.Peek() - .25)
			} else {
				set(zoom.Peek() + .25)
			}
			return true
		}).Children(func() {
			ui.Box().Draggable(pan, ui.DraggableOptions{}).Style(s.Cursor(s.CursorGrab)).Children(func() {
				ui.DynamicOn(func() [2]float32 { return [2]float32{zoom.Get(), win.Scale().Get() * win.Zoom()} }, func(v [2]float32) {
					w, h, gpu := sizes(d.w, d.h, v[0], v[1])
					ui.Box().Style(s.Width(w*gpu), s.Height(h*gpu), s.Align(s.Center), s.Justify(s.Center), s.NoShrink(true)).Children(func() {
						img := ui.Image(d.svg).Fit(ui.Contain).Style(s.Width(w), s.Height(h), s.NoShrink(true))
						if gpu > 1 {
							img.Style(s.Scale(gpu))
						}
					})
				})
			})
		})
	})
}
