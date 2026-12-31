# 独立 CLI 与 JSON / NDJSON Worker 指南

`nsh-mermaid-cli` 是零 NSH 依赖、零浏览器的独立可执行文件，适合在终端预览图表、CI 批量导出 SVG / PNG，或让 Go、Python、Node.js、Swift 等语言通过 stdin / stdout 调用。

## MDLB

当前源码支持 Merman DrawListBin v1。以下命令将二进制绘制指令保存到文件。

```sh
nsh-mermaid-cli render examples/sample.mmd --layout shoal --curve basis --compatibility v13 -o sample.mdlb
```

`--format mdlb` 和 `--format draw-list-bin` 等价。默认输入语义为 `v13`，`--compatibility v12` 可选择旧版语义。兼容模式与 SVG 输出配置各自独立。Shoal 支持曲线，自定义间距仍需 Dagre。

MDLB 不支持 SVG 后处理参数。命令行传入 `--padding`、`--stroke-width` 或 `--border-radius` 会报用法错误。Worker 传入对应字段或 `customCss` 会返回 `format_conflict`。

Worker 每行接收一条请求，例子如下。

```json
{"code":"flowchart LR\nA-->B","format":"mdlb","compatibility":"v13","layout":"shoal","curve":"bumpX"}
```

成功响应中的 `dataUri` 使用 `data:application/octet-stream;base64,` 前缀，解码后以 `MDLB` 开头。尺寸在绘制指令的 viewport 中。此格式走 Merman 原生绘制管线，不应用项目的 SVG 后处理或自研 XY 图样式。遇到不支持的场景会报错，调用方可改用 SVG。`max_svg_bytes` 同样限制原始 MDLB 的字节数。

## 下载预编译二进制

从 [GitHub Releases](https://github.com/2fa0/nsh-mermaid/releases) 下载对应平台压缩包（内置 `png` 支持、示例 `sample.mmd`、`USAGE.txt` 与文档）：

| 系统 | 架构 | 压缩包 |
| --- | --- | --- |
| macOS | Apple Silicon | `nsh-mermaid-cli-aarch64-apple-darwin.tar.gz` |
| macOS | Intel | `nsh-mermaid-cli-x86_64-apple-darwin.tar.gz` |
| Linux | x86_64 | `nsh-mermaid-cli-x86_64-unknown-linux-gnu.tar.gz` |
| Linux | arm64 | `nsh-mermaid-cli-aarch64-unknown-linux-gnu.tar.gz` |
| Windows | x86_64 | `nsh-mermaid-cli-x86_64-pc-windows-msvc.zip` |

```bash
# macOS / Linux
tar -xzf nsh-mermaid-cli-aarch64-apple-darwin.tar.gz
cd nsh-mermaid-cli-aarch64-apple-darwin
./nsh-mermaid-cli --help
./nsh-mermaid-cli render sample.mmd -o sample.svg
./nsh-mermaid-cli render sample.mmd -o sample.png --scale 2
```

```powershell
# Windows (PowerShell)
Expand-Archive nsh-mermaid-cli-x86_64-pc-windows-msvc.zip
cd nsh-mermaid-cli-x86_64-pc-windows-msvc
.\nsh-mermaid-cli.exe --help
.\nsh-mermaid-cli.exe render sample.mmd -o sample.svg
```

## 从源码构建

```bash
# 仅 SVG / 终端 / JSON
cargo build --release --no-default-features --features "fast,cli" --bin nsh-mermaid-cli

# 包含 PNG 导出（render -o *.png）
cargo build --release --no-default-features --features "fast,cli,png" --bin nsh-mermaid-cli
```

## 文件与管道模式（`render`）

```bash
nsh-mermaid-cli --help
nsh-mermaid-cli render --help

# SVG / PNG 输出（根据扩展名自动推断格式）
nsh-mermaid-cli render diagram.mmd -o diagram.svg
nsh-mermaid-cli render diagram.mmd -o dark.png --theme tokyo-night --transparent --scale 2
nsh-mermaid-cli render diagram.mmd -o cjk.png --font-file /path/NotoSansCJKsc-Regular.otf

# 管道：stdin 进、stdout 出
nsh-mermaid-cli render - --format svg < diagram.mmd > out.svg

# 终端渲染（重定向时默认无 ANSI；--color auto 按终端能力自动选择）
nsh-mermaid-cli render diagram.mmd --format unicode
nsh-mermaid-cli render diagram.mmd --format unicode --color auto

# 双色 Mono、VS Code / Shiki 主题、Web CSS 变量换肤与 XY Chart 悬停气泡
nsh-mermaid-cli render chart.mmd --format svg --bg '#0a1628' --fg '#60a5fa'
nsh-mermaid-cli render chart.mmd --format svg --shiki-theme ./tokyo-night.json
nsh-mermaid-cli render chart.mmd --format svg --theme tokyo-night --css-vars
nsh-mermaid-cli render chart.mmd --format svg --interactive

# 流程图布局、连线曲线与排版样式覆盖（SVG / PNG）
nsh-mermaid-cli render flow.mmd -o flow.svg --layout dagre --curve monotone-x --node-spacing 56 --layer-spacing 64
nsh-mermaid-cli render flow.mmd -o flow.png --scale 2 --padding 24 --font 'Inter' --font-size 14 --stroke-width 1.5 --border-radius 8
```

### 选择渲染预算

文件模式使用 `nsh-mermaid-cli render diagram.mmd --format svg --budget confirmed`。单次 JSON 和 Worker 在请求中传入 `"budget": "confirmed"`。省略时使用 `default`，未知档位会报错。

| 档位 | 去除首尾空白后的源码 | SVG 大小 | SVG 节点数 | SVG 画布面积 | 流程图边数 |
| --- | --- | --- | --- | --- | --- |
| `default` | 128 KiB | 4 MiB | 500 | 2400 万 | 1,000 |
| `confirmed` | 512 KiB | 16 MiB | 2000 | 9600 万 | 4,000 |
| `offline` | 不限 | 不限 | 不限 | 不限 | 不限 |

只对可信输入使用 `offline`。宿主若接收外部 JSON，应自行限制可选档位。三个档位都保留 30 秒协作式超时。终端输出也遵守源码、超时和流程图边数限制。分组连线按展开后的边数计算。各档位均保留 Merman 的终端布局工作量限制和原生 XY 终端图的画布限制。文件模式最多读取 512 KiB 原始输入，JSON 单次请求或 Worker 每行最多 8 MiB，PNG 导出最多 1600 万像素。

### 布局与样式覆盖参数

| 参数 | 取值 | 说明 |
| --- | --- | --- |
| `--layout` | `auto` \| `shoal` \| `dagre` | 流程图布局引擎（`auto` 在指定间距或为 SVG / PNG 指定 `--curve` 时自动走 `dagre`；`shoal` 固定间距，与 `--node-spacing` / `--layer-spacing` 互斥） |
| `--curve` | `basis` \| `linear` \| `step` \| `step-before` \| `step-after` \| `natural` \| `cardinal` \| `monotone-x` \| `monotone-y` \| `bump-x` \| `bump-y` \| `catmull-rom` | 流程图连线曲线样式 |
| `--node-spacing` | 正数（px） | 同层相邻节点水平间距 |
| `--layer-spacing` | 正数（px） | 层级间垂直间距 |
| `--padding` | 非负数（px） | 画布外边距 |
| `--font` | 字体名 | 覆盖默认字体族 |
| `--font-size` | 正数（px） | 覆盖基础标签字号 |
| `--stroke-width` | 非负数（px） | 覆盖连线与节点描边宽度 |
| `--border-radius` | 非负数（px） | 覆盖节点矩形圆角半径（传 `0` 可关闭默认圆角） |

单次 JSON 与 Worker 请求同样支持对应的 camelCase 字段（`layout`、`curve`、`nodeSpacing`、`layerSpacing`、`padding`、`font`、`fontSize`、`strokeWidth`、`borderRadius`）。`layout: "shoal"` 与 `nodeSpacing` / `layerSpacing` 同时出现时，无论是否 `strict`，都返回 `errorCode: "layout_conflict"`——Shoal 会把这几项静默忽略，所以直接报错。

### 文本转轮廓（仅 SVG）

```bash
nsh-mermaid-cli render diagram.mmd -o diagram.svg --outline-text
```

JSON 单次与 Worker 请求使用 `"outlineText": true`。开启后，SVG 里的每个 `<text>` 都会换成按**渲染机**字体生成的字形轮廓（`<path>`），查看端不再需要自己解析字体：iOS 18 起把中文字体移出了光栅器扫描的目录，`<text>` 里的中文在设备上会整段消失，转成轮廓后则与设备无关。

约束与失败方式：

- 转换后的 SVG 也受输出预算约束，默认上限为 4 MiB，`confirmed` 上限为 16 MiB。超限时文件模式不会写入文件，JSON 返回 `too_large`。

- 仅限 SVG；与 `--interactive` 互斥（轮廓化会丢掉悬停气泡），与 `--css-vars` 互斥（usvg 不解析 CSS 变量）。JSON 冲突返回 `errorCode: "outline_conflict"`。
- 有字符在已安装字体里找不到字形时**报错而不是静默丢字**：返回 `errorCode: "outline_failed"`，`error` 里列出缺失字符。库侧可用 `OutlineOptions::with_font_files` 追加字体文件。
- 输出是 usvg 归一化后的文档：CSS 解析为呈现属性，根节点写 `width` / `height` 而非 `viewBox`；画面与原 SVG 一致。
- 需要 `png` feature（与 PNG 导出共用 usvg 与系统字体栈）；未开启该 feature 的构建会在帮助里隐藏该参数，请求时返回 `errorCode: "outline_unsupported"`。

### 参数与退出码约束

- **不覆盖已有文件**：目标路径已存在时报错退出，需先删除或更换路径。
- **格式校验**：`--format` 与 `-o` 扩展名冲突会报错；`--scale` / `--font-file` 仅限 PNG（对 SVG 传 `--scale` 也会报错）；`--color` 仅限终端输出；`--layout` / `--curve` / `--node-spacing` / `--layer-spacing` / `--padding` / `--font` / `--font-size` / `--stroke-width` / `--border-radius` 不适用于 `unicode` / `ascii`，其中 `--padding`、`--stroke-width` 和 `--border-radius` 也不适用于 MDLB；`--layout shoal` 与 `--node-spacing` / `--layer-spacing` 同时传入会报错；PNG 字体栈全部未命中时在 `stderr` 提示。
- **轮廓化校验**：`--outline-text` 仅限 SVG，且与 `--interactive`、`--css-vars` 互斥。
- **Web 选项校验**：`--interactive` 与 `--css-vars` 仅限 SVG；`--css-vars` 需要带色板的主题（`--theme`、`--bg`/`--fg` 或 `--shiki-theme`）；`--shiki-theme` 与 `--theme` 互斥。
- **退出码**：`0` 成功、`1` 渲染或 I/O 失败、`2` 用法错误（未知主题与未知参数在读 stdin 前即失败）。

[桌面应用接入、SVG 预设与取消协议](embedding.md)

## JSON 单次模式与 NDJSON Worker 模式

单次模式（stdin 输入单个 JSON 对象）：

```bash
echo '{"code":"flowchart LR\nA-->B","theme":"tokyo-night","transparent":true}' \
  | nsh-mermaid-cli
```

常驻 Worker 模式（逐行收发 NDJSON，内置 panic 隔离与进程内共享 LRU 缓存）：

```bash
nsh-mermaid-cli --worker
```

Worker 对每个渲染请求返回一条响应。取消控制帧没有单独的响应。空白行和数组返回 `invalid_json`。显式传入的 `"id": null` 会原样返回，未传 `id` 时响应省略该字段。

成功响应示例：

```json
{"ok":true,"dataUri":"data:image/svg+xml;base64,...","width":182.0,"height":74.0}
```

### `strict` 诊断模式

- 请求传入 `"strict": true` 时，配置错误会显式失败：拼错主题、布局或曲线分别返回 `errorCode: "unknown_theme"`、`"unknown_layout"`、`"unknown_curve"`，超时或取消返回 `errorCode: "render_cancelled"`，源码/产物超限或解析失败会返回稳定错误码及可映射回原文的 `line` / `column`（先按原文解析，失败才重试实体解码，前置空行、CRLF 与中文均按原文行列计算）。`layout: "shoal"` 与 `nodeSpacing` / `layerSpacing` 的冲突不受 `strict` 影响，两种模式都返回 `errorCode: "layout_conflict"`。CLI 是同步渲染，不会排队，所以 `queue_busy`（对应库里的 `QueueFull` / `QueueTimeout`）只会出现在复用结构化错误的宿主里。
- 默认宽松模式下，无法反序列化（如缺少 `code` 或 JSON 损坏）返回 `ok: false` 与 `errorCode: "invalid_json"`；Worker 单行协议上限为 8 MiB，超长行返回 `request_too_large` 并继续处理下一行。
