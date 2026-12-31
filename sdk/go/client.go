// Package mermaid renders diagrams through a supervised beautiful-merman worker.
package mermaid

import (
	"bytes"
	"context"
	"errors"
	"sync"
	"time"
)

type Config struct {
	Path      string        // Defaults to BEAUTIFUL_MERMAN_WORKER, NSH_MERMAID_WORKER, application resources, then PATH.
	Timeout   time.Duration // Defaults to 15 seconds, including time spent waiting.
	CacheSize int           // Number of successful renders. Zero disables caching.
}

type Options struct {
	Theme       string `json:"theme,omitempty"`
	Transparent bool   `json:"transparent"`
	SVGProfile  string `json:"svgProfile,omitempty"`
	Font        string `json:"font,omitempty"`
	Background  string `json:"bg,omitempty"`
	Foreground  string `json:"fg,omitempty"`
	Accent      string `json:"accent,omitempty"`
}

type Result struct {
	SVG           []byte
	Width, Height float32
}

func (r Result) clone() Result { r.SVG = bytes.Clone(r.SVG); return r }

type RenderError struct {
	Code    string `json:"errorCode"`
	Message string `json:"error"`
	Line    uint32 `json:"line"`
	Column  uint32 `json:"column"`
}

func (e *RenderError) Error() string { return e.Code + ": " + e.Message }

var ErrClosed = errors.New("mermaid client closed")

type key struct {
	Code string
	Options
}
type flight struct {
	ctx     context.Context
	cancel  context.CancelFunc
	done    chan struct{}
	waiters int
	result  Result
	err     error
}

// Client shares one serial worker across concurrent callers.
type Client struct {
	config Config
	mu     sync.Mutex
	closed bool
	active map[key]*flight
	cache  map[key]Result
	order  []key
	slot   chan struct{}
	worker worker
}

func New(config Config) (*Client, error) {
	if config.Timeout < 0 || config.CacheSize < 0 {
		return nil, errors.New("negative timeout or cache size")
	}
	if config.Timeout == 0 {
		config.Timeout = 15 * time.Second
	}
	path, err := discover(config.Path)
	if err != nil {
		return nil, err
	}
	config.Path = path
	return &Client{config: config, active: make(map[key]*flight), cache: make(map[key]Result), slot: make(chan struct{}, 1)}, nil
}

// Render merges identical concurrent requests. Each caller owns its SVG bytes.
func (c *Client) Render(ctx context.Context, code string, opts Options) (Result, error) {
	// Each caller's waiting budget ends independently of process cleanup.
	ctx, cancelWait := context.WithTimeout(ctx, c.config.Timeout)
	defer cancelWait()
	if err := ctx.Err(); err != nil {
		return Result{}, err
	}
	k := key{code, opts}
	c.mu.Lock()
	if c.closed {
		c.mu.Unlock()
		return Result{}, ErrClosed
	}
	if r, ok := c.cache[k]; ok {
		c.mu.Unlock()
		return r.clone(), nil
	}
	f := c.active[k]
	if f == nil || f.ctx.Err() != nil {
		shared, cancel := context.WithTimeout(context.Background(), c.config.Timeout)
		f = &flight{ctx: shared, cancel: cancel, done: make(chan struct{})}
		c.active[k] = f
		go c.run(shared, k, f)
	}
	f.waiters++
	c.mu.Unlock()
	select {
	case <-ctx.Done():
		c.mu.Lock()
		f.waiters--
		if f.waiters == 0 && c.active[k] == f {
			delete(c.active, k)
			f.cancel()
		}
		c.mu.Unlock()
		return Result{}, ctx.Err()
	case <-f.done:
		if err := ctx.Err(); err != nil {
			return Result{}, err
		}
		if re, ok := f.err.(*RenderError); ok {
			owned := *re
			return Result{}, &owned
		}
		return f.result.clone(), f.err
	}
}

func (c *Client) run(ctx context.Context, k key, f *flight) {
	defer f.cancel()
	select {
	case c.slot <- struct{}{}:
		if f.err = ctx.Err(); f.err == nil {
			f.result, f.err = c.worker.render(ctx, c.config.Path, k)
		}
		<-c.slot
	case <-ctx.Done():
		f.err = ctx.Err()
	}
	c.mu.Lock()
	defer c.mu.Unlock()
	if c.active[k] == f {
		delete(c.active, k)
		if !c.closed && f.err == nil && c.config.CacheSize > 0 {
			if len(c.order) >= c.config.CacheSize {
				delete(c.cache, c.order[0])
				c.order = c.order[1:]
			}
			c.order = append(c.order, k)
			c.cache[k] = f.result
		}
	}
	close(f.done)
}

// Close cancels outstanding work and reaps the child process.
func (c *Client) Close() error {
	c.mu.Lock()
	c.closed = true
	for _, f := range c.active {
		f.cancel()
	}
	c.cache = nil
	c.order = nil
	c.mu.Unlock()
	c.slot <- struct{}{}
	c.worker.stop()
	<-c.slot
	return nil
}
