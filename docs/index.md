---
title: beautiful-merman — Native Mermaid rendering in Rust
description: Render Mermaid diagrams to SVG, PNG, or terminal ASCII in pure Rust with zero WebView and zero Node.js. Includes a CLI, lightweight Worker, Go/MyGo SDK, and Native Shell (NSH) components.
---

# beautiful-merman · Native Mermaid rendering in Rust

**Render Mermaid diagrams to SVG, PNG, or terminal ASCII in Rust — no browser or Node.js required.**

Use it directly as a Rust library or CLI, as native components in [Native Shell (NSH)](https://nsh.dev/), or to render fenced Mermaid blocks in MyGo Markdown views. Powered by [Merman](https://github.com/Latias94/merman) (`0.14.0`).

[![License](https://img.shields.io/badge/license-Apache--2.0-blue.svg)](https://github.com/2fa0/beautiful-merman/blob/main/LICENSE)
[![Release](https://img.shields.io/github/v/release/2fa0/beautiful-merman?label=release)](https://github.com/2fa0/beautiful-merman/releases)

![beautiful-merman light, dark, and terminal ASCII preview](https://raw.githubusercontent.com/2fa0/beautiful-merman/main/assets/preview.png)

## Documentation

| Guide | Description |
| --- | --- |
| [Rust Quick Start](quickstart-rust.md) | Headless SVG, PNG (`resvg`), and terminal ASCII/Unicode rendering, Shiki themes, XY charts, and render budgets |
| [CLI & JSON Worker Guide](cli.md) | Prebuilt `bmerman` binaries for 5 targets, file/pipe options, persistent NDJSON `--worker`, and `strict` diagnostics |
| [NSH Integration Guide](nsh.md) | `<MermaidViewer>`, `<TextView>` Markdown adapter, streaming debounce, `MermaidBridge`, and Rust `mermaid_view()` |
| [Go & MyGo Guide](embedding.md) | Go SDK, standalone lightweight `beautiful-merman-worker`, and MyGo Markdown adapter |
| [Compatibility Matrix](compatibility.md) | Diagram coverage, runnable samples, manual visual checks, and font notes |

## Quick Links

- [GitHub Repository (`2fa0/beautiful-merman`)](https://github.com/2fa0/beautiful-merman)
- [Releases & Prebuilt Archives](https://github.com/2fa0/beautiful-merman/releases)
- [Changelog & Upgrade Notes](https://github.com/2fa0/beautiful-merman/blob/main/CHANGELOG.md)
- [AI Agent Integration Skill (`SKILL.md`)](https://github.com/2fa0/beautiful-merman/blob/main/SKILL.md)
- [中文 README](https://github.com/2fa0/beautiful-merman/blob/main/README.zh-CN.md)

## Install (0.11.0)

Requires **Rust 1.97+**. No browser or Node.js runtime.

- **Headless Rust crate:**
  ```toml
  beautiful-merman = { git = "https://github.com/2fa0/beautiful-merman", tag = "0.11.0", default-features = false, features = ["fast"] }
  ```
- **Standalone CLI / worker:** download from [GitHub Releases](https://github.com/2fa0/beautiful-merman/releases) or build with `--features "fast,cli,png"`.
- **NSH app (TSX / Rust):** `nsh add github:2fa0/beautiful-merman@0.11.0`
- **Go SDK / MyGo:** `github.com/2fa0/beautiful-merman/sdk/go@v0.2.0` and `github.com/2fa0/beautiful-merman/adapters/mygo@v0.2.0`
