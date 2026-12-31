<div align="center">

# beautiful-merman · Native Mermaid rendering in Rust

**Render Mermaid diagrams to SVG, PNG, or terminal text in Rust — no browser or Node.js required.**

Use it directly as a Rust library or CLI, as native components in [Native Shell (NSH)](https://nsh.dev/), or to render fenced Mermaid blocks in MyGo Markdown views.<br/>
Powered by [Merman](https://github.com/Latias94/merman) (`0.14.0`) with a [`beautiful-mermaid`](https://github.com/lukilabs/beautiful-mermaid)–inspired two-color theming engine.

[![License](https://img.shields.io/badge/license-Apache--2.0-blue.svg)](LICENSE)
[![Release](https://img.shields.io/github/v/release/2fa0/beautiful-merman?label=release)](https://github.com/2fa0/beautiful-merman/releases)
[![Release Workflow](https://github.com/2fa0/beautiful-merman/actions/workflows/release.yml/badge.svg)](https://github.com/2fa0/beautiful-merman/actions/workflows/release.yml)

[简体中文](README.zh-CN.md) · **English**

[Pick Your Entry Point](#pick-your-entry-point) · [Gallery](#gallery) · [Quick Start](#quick-start) · [Built-in Themes](#built-in-themes) · [Relation to Merman](#relation-to-merman) · [Documentation](#documentation)

<br/>

![beautiful-merman light, dark, and terminal ASCII preview](assets/preview.png)

</div>

---

> Released in `0.11.0`: renamed from `nsh-mermaid` to `beautiful-merman`, CLI renamed to `bmerman`, Go SDK & MyGo modules at `v0.2.0` under `github.com/2fa0/beautiful-merman`. See [CHANGELOG.md](CHANGELOG.md) for migration notes.

## Pick Your Entry Point

Requires **Rust 1.97+**. `rust-version` is a package-level declaration that Cargo cannot lower per feature: the headless-only dependency floor is 1.95, but the package is checked against 1.97. No browser or Node.js runtime:

| Use case | Install | Guide |
| --- | --- | --- |
| **Rust library** (SVG, Data URI, PNG, terminal Unicode/ASCII) | `beautiful-merman = { git = "https://github.com/2fa0/beautiful-merman", tag = "0.11.0", default-features = false, features = ["fast"] }` | [Rust Quick Start](docs/quickstart-rust.md) |
| **CLI** (export SVG/PNG or terminal preview from scripts) | Download [GitHub Releases](https://github.com/2fa0/beautiful-merman/releases) or `--features "fast,cli,png"` | [CLI & Worker Guide](docs/cli.md) |
| **NSH app / AI chat UI** (`<MermaidViewer>`, `<TextView>`, streaming, SVG/PNG export) | `nsh add github:2fa0/beautiful-merman@0.11.0` | [NSH Integration Guide](docs/nsh.md) |
| **MyGo / Go desktop apps** (Go SDK, lightweight Worker, Markdown adapter) | `github.com/2fa0/beautiful-merman/sdk/go@v0.2.0` and `adapters/mygo@v0.2.0` | [Go & MyGo Guide](docs/embedding.md) |

- **Text as outlines on demand**: `to_outlined_svg()` / `--outline-text` / `"outlineText": true` turn every `<text>` into glyph paths taken from the rendering host's fonts, so a viewer that ships no CJK face (iOS 18+ moved its Chinese font out of the directories a rasterizer scans) still draws the labels; a character no installed font covers is reported instead of silently dropped.
- **`resvg`-safe by default**: Uses `SvgPipeline::resvg_safe()` (no `<foreignObject>`), pure-Rust sRGB color mixing, automatic `viewBox` padding, and transparent canvas support.
- **Shared SVG & low memory overhead**: `RenderedDiagram` shares SVG markup behind an `Arc<String>`, encodes Data URIs on demand via `to_data_uri()`, and reuses the submitted image source when only layout bounds change.
- **Built for AI streaming & concurrency**: Streaming debounce retains the last valid diagram; bounded `RenderScheduler` orders its queue by `RenderPriority`, deduplicates in-flight renders, cancels on last subscriber drop, and reports queue pressure as structured `QueueFull` / `QueueTimeout` errors; 64-entry / 16 MiB zero-copy `Arc` LRU cache with tiered budgets (128 KiB source / 4 MiB SVG / 24 MP canvas / 500 nodes / 1,000 flowchart edges / 2 s by default — "render anyway" raises them, it does not remove them), enforced on terminal rendering too with cancellation support.
- **CLI budget tiers & stability**: CLI and JSON Worker accept `--budget default|confirmed|offline`; fixes wide multi-series XY chart legend clipping, ANSI16 color loss, non-finite style values, and single-line streaming fence close identity churn.
- **Native XY Chart pipeline**: Dedicated `xychart-beta` renderer with rounded bars, smooth curves, dot grid, monochromatic series palettes, plus optional CSS-variable web theming and pure-CSS `:hover` tooltips.

---

## Gallery

Every image below is rendered directly by `beautiful-merman` in pure Rust. Coverage, samples, and visual check records live in the [compatibility matrix](docs/compatibility.md).

| | |
| :---: | :---: |
| ![Sequence Diagram (catppuccin-mocha)](assets/gallery/sequence.png)<br/>**Sequence** · `catppuccin-mocha` | ![State Diagram (dracula)](assets/gallery/state.png)<br/>**State** · `dracula` |
| ![Entity Relationship Diagram (nord)](assets/gallery/er.png)<br/>**ER** · `nord` | ![Class Diagram (github-light)](assets/gallery/class.png)<br/>**Class** · `github-light` |
| ![Pie Chart (tokyo-night-storm)](assets/gallery/pie.png)<br/>**Pie (Categorical Palette)** · `tokyo-night-storm` | ![Gantt Chart (catppuccin-latte)](assets/gallery/gantt.png)<br/>**Gantt (Categorical Palette)** · `catppuccin-latte` |

Built-in themes and 2-color Mono Mode (`bg: "#0a1628"`, `fg: "#60a5fa"`):

![Themes and Mono Mode Showcase](assets/gallery/themes.png)

---

## Quick Start

### 1. NSH App (TSX)

Drop interactive diagrams (zoom, fullscreen, source view, copy, and on-demand SVG / PNG export) straight into Markdown chat messages or standalone cards:

```tsx
import { TextView } from "nsh/base";
import { MermaidViewer, createMermaidCodeBlockRenderer } from "beautiful-merman/tsx";

// Option A: render ```mermaid blocks inside nsh/base <TextView />
export function MarkdownMessage({ markdown, id }: { markdown: string; id: string }) {
  const renderCodeBlock = createMermaidCodeBlockRenderer({ streamIdPrefix: id });
  return <TextView markdown={markdown} renderCodeBlock={renderCodeBlock} />;
}

// Option B: standalone interactive viewer (theme="auto" + transparent by default)
export function DiagramCard({ code }: { code: string }) {
  return <MermaidViewer code={code} borderRadius={8} strokeWidth={1.5} />;
}
```

> Full TSX props, streaming options, `MermaidBridge` export helpers, and the Rust `mermaid_view()` builder are documented in [docs/nsh.md](docs/nsh.md).

### 2. Headless Rust Crate

```toml
[dependencies]
beautiful-merman = { git = "https://github.com/2fa0/beautiful-merman", tag = "0.11.0", default-features = false, features = ["fast"] }
```

```rust
use beautiful_merman::{RenderOptions, render_mermaid};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let diagram = render_mermaid(
        "flowchart LR\n  A[Input] --> B[Render] --> C[Done]",
        &RenderOptions::default(),
    )?;
    std::fs::write("diagram.svg", diagram.svg())?;
    Ok(())
}
```

> **Upgrading from 0.8 to 0.9**: `RenderOptions` and `RenderOptionOverrides` are now `#[non_exhaustive]` and add `layout` / `curve` fields; `MermaidViewProps` grows to 36 fields; NSH dependency bumps to `0.11`. `--layout shoal` conflicts with curve/spacing options, and `MermaidBridge` export methods strictly validate `layout` / `curve`. See [CHANGELOG.md](CHANGELOG.md) for details.

> PNG export (`png` feature), terminal ASCII/Unicode, Shiki theme JSON, XY charts, and render budgets: [docs/quickstart-rust.md](docs/quickstart-rust.md).

[Embed the worker with Go or MyGo](docs/embedding.md)

### 3. Standalone CLI & NDJSON Worker

```bash
# Export SVG, PNG, or terminal preview
bmerman render diagram.mmd -o diagram.svg
bmerman render diagram.mmd -o diagram.png --scale 2 --theme tokyo-night
bmerman render diagram.mmd --format unicode

# Persistent NDJSON worker (panic-isolated with in-process LRU cache)
bmerman --worker
```

> Platform archives, CLI flags, exit codes, and the `strict` JSON protocol: [docs/cli.md](docs/cli.md).

---

## Built-in Themes

15 curated themes, `auto` (tracks system light/dark with `tokyo-night-light` / `tokyo-night`), and Mermaid's 5 classic presets (`default`, `dark`, `forest`, `neutral`, `base`):

| Light | Dark |
| --- | --- |
| `zinc-light`, `github-light`, `tokyo-night-light` | `zinc-dark`, `github-dark`, `tokyo-night`, `tokyo-night-storm` |
| `catppuccin-latte`, `nord-light`, `solarized-light` | `catppuccin-mocha`, `nord`, `solarized-dark`, `dracula`, `one-dark` |

Also supports **Mono Mode** (derive a full palette from just `bg` + `fg`) and direct **VS Code / Shiki theme** loading (`from_shiki_theme_json` / `fromShikiTheme`).

---

## Relation to Merman

| Layer | Responsibility |
| --- | --- |
| **Merman** | Mermaid grammar, layout, base SVG, and terminal ASCII core |
| **`beautiful-merman`** | Source preprocessing & entity decoding, theming & categorical recoloring, `resvg`-safe post-processing, native XY charts, cache & `RenderScheduler`, NSH components & bridge, PNG export, CLI, Worker |
| **Your host** | When to render, where to display, and where exports go |

---

## Documentation

- [NSH Integration Guide](docs/nsh.md): `<MermaidViewer>`, `<TextView>` adapter, streaming, `MermaidBridge`, `mermaid_view()`
- [Rust Quick Start](docs/quickstart-rust.md): headless SVG / PNG / terminal output, Shiki themes, XY charts, troubleshooting
- [CLI & Worker Guide](docs/cli.md): prebuilt downloads, file/pipe options, NDJSON worker, `strict` diagnostic mode
- [Compatibility Matrix](docs/compatibility.md): diagram coverage, runnable samples, visual checks, font notes
- [AI Agent Skill (SKILL.md)](SKILL.md): integration routing, copy-paste snippets, and constraints for AI coding agents
- [Changelog & Upgrade Notes](CHANGELOG.md): release history and breaking upgrade guides (including `0.8 -> 0.9`, `0.7 -> 0.8`)

### Feature Flags

| Feature | Default | Description |
| --- | :---: | --- |
| `nsh` | Yes | NSH native components (`MermaidView` / `mermaid_view()`) and `MermaidBridge` |
| `fast` | Yes | Merman compact SVG fast path with automatic Mermaid v12 fallback |
| `cli` | No | Standalone zero-NSH `bmerman` binary |
| `png` | No | PNG rasterization via `resvg` (`to_png`, CLI `-o *.png`, `MermaidBridge`) and text outlining (`to_outlined_svg`, CLI `--outline-text`) |

### Development & Testing

```bash
cargo test --no-default-features                     # Headless engine, themes, and ASCII tests
cargo test --no-default-features --features fast,cli,png  # PNG export and CLI file mode tests
cargo test --all-features                            # Full suite including headless NSH engine tests
cd examples/demo && nsh run --target macos           # Run the interactive macOS NSH demo app
```

---

## License

Licensed under the [Apache License, Version 2.0](LICENSE).
