---
name: beautiful-merman
description: 接入、升级或排查 beautiful-merman（原 nsh-mermaid）。适用于 NSH 原生界面与流式 Markdown、无头 Rust、CLI（bmerman）导出、Go/MyGo 或跨语言 NDJSON Worker，以及 SVG、PNG、终端字符画和 MDLB 绘制问题。仅编写 Mermaid 图表语法时无需此技能。
---

# beautiful-merman 接入与排查

## 先核对版本和宿主

先看宿主的依赖声明、锁文件或实际二进制。保留已有依赖来源和版本选择，按需打开下表中的文档。

- **Git 标签 `0.11.0`（当前工作区）** 由 `nsh-mermaid` 更名为 `beautiful-merman`，CLI 更名为 `bmerman`，Go 模块路径迁移到 `github.com/2fa0/beautiful-merman`。使用 NSH 0.12 和 Merman 0.14。安装该标签可用 `nsh add github:2fa0/beautiful-merman@0.11.0`。
- **Git 标签 `0.10.0` 及更早版本** 使用旧包名 `nsh-mermaid` 和旧命令 `nsh-mermaid-cli`（`0.9.0` 及更早使用 NSH 0.11 和 Merman 0.12.4）。
- 构建根包需要 Rust 1.97+。核对 [Cargo.toml](Cargo.toml)、[NSH 清单](nsh.json) 和宿主实际启用的 features。已有同名依赖时修改原条目。

| 宿主或任务 | 入口 | 需要细节时查阅 |
| --- | --- | --- |
| NSH、AI 对话或原生 UI | `MermaidViewer`、`MermaidDiagram`、`mermaid_view()` | [NSH 接入](docs/nsh.md) |
| 无头 Rust、终端渲染 | `render_mermaid`、`render_mermaid_ascii` | [Rust 快速入门](docs/quickstart-rust.md) |
| 文件转换、管道、PNG、文字转路径 | `bmerman render` | [CLI 参数与诊断](docs/cli.md) |
| Go、MyGo、其他语言常驻渲染 | 独立 Worker 或完整 CLI 的 `--worker` | [嵌入指南](docs/embedding.md)、[协议 v1](protocol/v1.schema.json) |

## NSH 与流式 Markdown

从 `beautiful-merman/tsx` 导入组件。需要工具栏、缩放和导出时选 `MermaidViewer`，只展示图表用 `MermaidDiagram`。Rust UI 保留默认的 `nsh,fast`。

给 `nsh/base` 的 `TextView` 接入流式消息时，传入完整 Markdown，让适配器识别 `mermaid` 和 `mmd` 围栏。直接调用图表组件或渲染接口时只传围栏内的源码。

```tsx
import { TextView } from "nsh/base";
import { createMermaidCodeBlockRenderer } from "beautiful-merman/tsx";

function Message(props: { markdown: string; id: string; streaming: () => boolean }) {
  const renderCodeBlock = createMermaidCodeBlockRenderer({
    streamIdPrefix: props.id,
    streaming: props.streaming,
  });
  return <TextView markdown={props.markdown} renderCodeBlock={renderCodeBlock} />;
}
```

- 消息前缀只能隔离不同消息。同一消息有多个同首行图表时，提供稳定的块 ID、索引或 `streamId` 回调。保留宿主的代码高亮时，用 `renderFallback` 处理其他语言。
- 默认复制和导出操作需要宿主的 `clipboard` 权限。也可分别提供 `onCopySource`、`onExportSvg`、`onExportPng`。导出 PNG 前检查 `getMermaidCapabilities().png`。
- 默认显示 SVG。设置 `nativeCanvas` 或提供 `onNodePress` 启用画布，显式 `nativeCanvas={false}` 可关闭。自研 XY 图、显式 `padding`、部分样式和图元会回退到 SVG，此时没有节点事件。事件的 `index` 仅对本次绘制有效，`id` 可能为 `null`。

## 无头 Rust

关闭默认 features，按需开启 `fast`。例如宿主与本仓库同级时，在已有的 `[dependencies]` 下使用以下条目。

```toml
beautiful-merman = { path = "../beautiful-merman", default-features = false, features = ["fast"] }
```

```rust
use beautiful_merman::{AsciiRenderOptions, RenderOptions, render_mermaid, render_mermaid_ascii};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let source = "flowchart LR\nA[输入] --> B[输出]";
    let diagram = render_mermaid(source, &RenderOptions::default())?;
    println!("{} × {}", diagram.width(), diagram.height());
    std::fs::write("diagram.svg", diagram.svg())?;
    println!("{}", render_mermaid_ascii(source, &AsciiRenderOptions::default())?);
    Ok(())
}
```

- 使用 builder 或 `Default` 构造选项。通过访问器读取结果，按需调用 `diagram.to_data_uri()`。根包关闭默认 features 后仍可渲染终端字符画，纯 ASCII 用 `.use_ascii(true)`。
- 开启 `png` 后可调用 `diagram.to_png(2.0)` 或 `diagram.to_outlined_svg()`。缺字时检查渲染机字体，用 `PngOptions` 或 `OutlineOptions` 的 `with_font_files` 补充。CSS 变量模式不能用于 PNG。
- 需要绘制指令时用 `render_draw_list_binary(source, &options)`。排查语法错误时用 `diagnose(source)`。主题可用 `RenderOptions::with_theme`、`RenderOptions::mono` 或 `from_shiki_theme_json`。

## 选择可执行文件

在仓库根目录按需执行对应命令。单独构建轻量包，避免 Cargo 在联合构建时合并 CLI 的 `merman/ascii` 依赖。

```sh
# 文件、终端、PNG、轮廓化和常驻协议
cargo build --locked --release --no-default-features --features fast,cli,png --bin bmerman
target/release/bmerman render examples/sample.mmd --format svg

# 由宿主监督的常驻子进程
cargo build --locked --profile embedded -p beautiful-merman-worker
export BEAUTIFUL_MERMAN_WORKER="$PWD/target/embedded/beautiful-merman-worker-embedded"
"$BEAUTIFUL_MERMAN_WORKER" --capabilities
```

- 发布包内的轻量文件名为 `beautiful-merman-worker`。根包的 `--features worker,fast` 仍保留终端依赖。轻量包保留 Merman 全部默认图表类型，支持 SVG 和 MDLB。需要 PNG 文件或 portable SVG 时选启用 `png` 的完整 CLI。
- CLI 文件模式用 `-o` 指定新路径，已有文件不会被覆盖。`--outline-text` 仅限 SVG，与 `--interactive`、`--css-vars` 互斥。终端输出用 `--format unicode` 或 `--format ascii`。
- 完整 CLI 的 release 构建可捕获渲染 panic。`embedded` 采用 `panic=abort`，宿主需处理子进程退出、当前请求失败和后续重启。Go 优先复用 [Go SDK](sdk/go) 与 [MyGo 适配器](adapters/mygo)，退出时关闭客户端。

## Worker 协议与回退

先运行 `--capabilities` 检查 `protocolVersion`、`formats`、`svgProfiles`、`cancel` 和限制，再用 `--worker` 启动常驻进程。每行写一个 UTF-8 JSON 对象并刷新，按 ID 匹配回复。以下两行可分别用于验证原生 SVG 和 MDLB。

```jsonl
{"protocolVersion":1,"id":1,"code":"flowchart LR\nA-->B","output":"svg","svgProfile":"native","strict":true}
{"protocolVersion":1,"id":2,"code":"flowchart LR\nA-->B","format":"mdlb","strict":true}
```

- 先检查 `ok`。SVG 默认返回 `dataUri`，指定 `output: "svg"` 后读取 `svg`、`width`、`height`。`web` 是默认配置，`native` 保留文字，`portable` 转为路径。后两者拒绝自定义 CSS、CSS 变量和交互。
- MDLB 读取 `dataUri`，解码后以 `MDLB` 开头，尺寸在 viewport 中。省略 `output`、`svgProfile` 和 SVG 后处理参数，包括 `padding`、`strokeWidth`、`borderRadius`。若场景不支持 MDLB，可改用 SVG。按[兼容性样例](docs/compatibility.md)验证目标图表，分别测试所需输出格式。
- Worker 串行渲染。需要及时取消时只保留一个在途请求，使用唯一整数 ID，另起一行发 `{"cancel":1}`。控制帧没有独立回复，丢弃过期结果。严格模式下取消和超时都可能返回 `render_cancelled`。
- 失败时读取 `error` 和可用的 `errorCode`、`line`、`column`。非法 JSON 或超长行可能没有 ID。请求上限 8 MiB，响应上限 32 MiB，单次渲染超时上限 30 秒。

## 交付前核对

- 输入语义默认 `v13`，旧语义选 `compatibility: "v12"`。独立选择 SVG 输出配置。Shoal 支持曲线，自定义节点或层间距时使用 Dagre，避免 `layout_conflict`。
- 外部输入从 `default` 预算开始。用户确认后再放宽到 `confirmed`，TSX 的 `bypassLimits` 也只升到此档。`offline` 留给可信离线输入，CLI 仍保留超时、读入和光栅化限制。
- 用宿主实际依赖或二进制跑一张目标图和一条错误输入。流式场景验证多图隔离与取消，导出场景验证中文字体和目标格式。说明已验证的版本、命令和仍未覆盖的平台。
