# 在桌面应用中嵌入 Mermaid

应用启动时创建一个客户端，多个 Markdown 视图共享同一个 Worker。退出时调用 `Close` 回收子进程。Go SDK 只依赖标准库，MyGo 适配包单独维护。

## 选择可执行文件

| 文件 | 适用场景 |
| --- | --- |
| `beautiful-merman-worker` | 常驻渲染。支持原生 SVG 和 MDLB，进程异常退出后由宿主重新启动 |
| `bmerman` | 同一协议。启用 `png` 后可将文字转成路径，适合查看端缺少字体的场景 |

从源码构建轻量版需要在仓库根目录运行以下命令。

```sh
cargo build --locked --profile embedded -p beautiful-merman-worker
export BEAUTIFUL_MERMAN_WORKER="$PWD/target/embedded/beautiful-merman-worker-embedded"
"$BEAUTIFUL_MERMAN_WORKER" --capabilities
```

单独构建 `beautiful-merman-worker` 可保留 Merman 默认支持的全部图表类型，同时省去终端渲染依赖。发布包沿用 `beautiful-merman-worker` 文件名。根包的 `worker` feature 仍可用，它与 Rust 库和 CLI 共享 ASCII 支持。

指定 `--target` 时，产物在 `target/<目标三元组>/embedded/`。旧的 `--profile xylring` 继续可用。两个紧凑配置都采用 `panic=abort`，渲染器 panic 会结束进程。

带 Worker 的 Release 提供 `manifest.json`。在 `workers` 中按 Go 的 `os` 和 `arch` 选取文件，下载同一 Release 下的 `file`，核对压缩包的 `sha256` 后解压。Windows 使用 zip，其他平台使用 tar.gz。可执行文件位于包根目录。macOS 应用发布时按宿主的签名流程签署 Worker。

## 接入本地 Go 项目

在与 beautiful-merman 同级的应用目录执行以下命令。仅使用 SDK 时跳过第二条。

```sh
go mod edit -replace=github.com/2fa0/beautiful-merman/sdk/go=../beautiful-merman/sdk/go
go mod edit -replace=github.com/2fa0/beautiful-merman/adapters/mygo=../beautiful-merman/adapters/mygo
```

添加导入后执行 `go mod tidy`。SDK 使用 Go 1.22 或更新版本，MyGo 适配包按 MyGo v1.0.0-beta.17 使用 Go 1.27.3 或更新版本。应用需要同时指定两个本地路径，因为 Go 不继承依赖模块的 replace 指令。

```go
import (
    "context"
    mermaid "github.com/2fa0/beautiful-merman/sdk/go"
)

func render(ctx context.Context, client *mermaid.Client, code string) (mermaid.Result, error) {
    return client.Render(ctx, code, mermaid.Options{
        SVGProfile: "native", Theme: "github-dark", Transparent: true,
    })
}
```

结果包含 `SVG []byte`、`Width` 和 `Height`。用 `errors.As` 提取 `*mermaid.RenderError` 的错误码、行和列。缺少位置信息时行列为 0。

SDK 依次检查 `Config.Path`、`BEAUTIFUL_MERMAN_WORKER`、`NSH_MERMAID_WORKER`、应用同目录、macOS 的 `Contents/Resources` 和 `Contents/Helpers`、系统 PATH。显式指定的路径无效时直接返回错误。同一目录下按 `beautiful-merman-worker`、`bmerman`、`nsh-mermaid-worker`、`nsh-mermaid-cli` 的顺序查找。Windows 自动识别 `.exe`。

## 在 MyGo 注册代码块

```go
import (
    mermaid "github.com/2fa0/beautiful-merman/sdk/go"
    mermaidmygo "github.com/2fa0/beautiful-merman/adapters/mygo"
    "github.com/egoist/mygo/ui/markdown"
)

func attach(opts *markdown.Options) (*mermaid.Client, error) {
    client, err := mermaid.New(mermaid.Config{CacheSize: 64})
    if err != nil {
        return nil, err
    }
    if opts.Code == nil {
        opts.Code = make(map[string]func(*markdown.CodeBlockView))
    }
    opts.Code["mermaid"] = mermaidmygo.New(client).CodeBlock
    return client, nil
}
```

在创建视图前调用 `attach`。若找不到可执行文件，保留原有 Markdown 配置。应用退出时关闭返回的客户端。已有应用可将自己的环境变量值传给 `Config.Path`。

未闭合的围栏、等待渲染和渲染失败时，组件显示默认代码块。关闭视图会取消订阅。相同源码和选项共享渲染任务，最后一个订阅者离开时才取消任务。每次调用默认最多等待 15 秒，包含排队时间。超时后可立即重试，旧任务回收子进程的时间计入新任务的排队时间。SDK 拒绝非 UTF-8 的源码和选项。SDK 按成功结果的数量限制缓存，0 关闭 SDK 缓存。每个适配器另保留最近插入的 32 张已解析图，重新挂载时可直接显示。进程退出或响应 ID 错误会使当前请求失败，下次请求重新启动 Worker。

适配器跟随浅色和深色主题。按住 Ctrl 或 Cmd 滚动、双指缩放或使用工具栏调整比例，拖动平移，点击百分比复位。组件根据设备像素比和窗口缩放限制栅格尺寸，超过上限的部分由 GPU 放大。通过 `Options`、`Frame`、`Toolbar` 和 `OnError` 自定义主题、容器、工具栏和错误提示。

## Worker 协议 v1

两个程序都支持 `--capabilities`。读取 `protocolVersion`、`svgProfiles`、`cancel` 和各项上限，再以 `--worker` 启动常驻进程。每行写一个 UTF-8 JSON 对象，换行后刷新。请求示例如下。

```json
{"protocolVersion":1,"id":42,"code":"flowchart LR\nA[输入]-->B[输出]","svgProfile":"native","output":"svg","strict":true,"timeoutMs":5000}
```

成功时读取 `svg`、`width` 和 `height`。省略 `output` 时仍返回 Base64 编码的 `dataUri`。省略版本等同于 v1，其他版本返回 `unsupported_protocol`。输入行上限 8 MiB，输出 JSON 上限 32 MiB，超限分别返回 `request_too_large` 和 `response_too_large`。格式错误和超长输入可能没有 ID。渲染预算另见 CLI 指南。

| svgProfile | 行为 |
| --- | --- |
| web（默认） | 沿用现有 SVG 输出，可启用 CSS 变量或交互 |
| native | 使用 resvg 兼容管线、固定根尺寸和 viewBox，保留文字及引擎样式 |
| portable | 在 native 基础上转为路径并解析样式，要求 png 功能和渲染机字体 |

两个原生模式都拒绝 `customCss`、`cssVars:true` 和 `interactive:true`。MDLB 仅使用 dataUri，不接受 SVG 预设。轻量版请求 portable 会返回 `outline_unsupported`。缺字可能触发 `outline_failed`。

每个 Worker 串行绘制。需要及时取消时，每次只发一个渲染请求，使用唯一整数 ID，在等待响应期间写入单独一行 `{"cancel":42}`。控制帧不产生额外回复，ID 按 JSON 原文匹配。已完成的请求仍可能返回成功，宿主应丢弃过期结果。开启 strict 后，取消与超时都返回 `render_cancelled`。渲染截止时间从开始处理时计算，上限 30 秒，0 表示立即超时。取消需要引擎到达检查点，Go SDK 在取消后额外等待最多 250 毫秒，再终止无响应的子进程。

仓库中的 `protocol/v1.schema.json` 描述消息结构。完整的错误码、主题和布局选项见 [CLI 指南](cli.md)。
