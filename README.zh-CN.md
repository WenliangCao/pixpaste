# Pixpaste

[English](README.md) | 简体中文

Pixpaste 是 macOS 上的截图与贴图工具：截下屏幕，再把截图贴在屏幕上。它常驻菜单栏，用 Rust 和 [Native Shell（NSH）](https://nsh.dev) 写成，界面为中文。

[下载最新版本](https://github.com/WenliangCao/pixpaste/releases/latest) · [0.2.0 更新内容](https://github.com/WenliangCao/pixpaste/releases/tag/v0.2.0)

## 安装

需要 macOS 14 或更高版本，以及 Apple 芯片的 Mac。

1. 下载 `Pixpaste-0.2.0-macos-arm64.zip`，解压后把 `Pixpaste.app` 拖进「应用程序」。
2. 应用使用开发证书签名，尚未经 Apple 公证。如果 macOS 阻止打开，请到 `系统设置 → 隐私与安全性` 选择仍要打开。
3. 首次截图时授予「屏幕录制」权限，然后重新打开 Pixpaste。「辅助功能」权限是可选的，授予后还能识别单个控件。

Pixpaste 没有 Dock 图标，启动时也没有窗口。再次打开应用会显示偏好设置。

## 功能

**截图**

- 在任意应用里按 `F1`，所有显示器的画面会立刻定格，前台应用不会失去焦点。快捷键可以在偏好设置里更换。
- 自动框出指针下的窗口、控件或画面区域，点一下就能选中。用 `Tab`、`Shift+Tab` 或滚轮切换到更大或更小的一层。没有「辅助功能」权限时，仍能识别窗口和画面区域。
- 拖动鼠标自由框选（按住 `Shift` 为正方形），选好后可以移动，也可以用 8 个控制点或键盘调整大小。
- 放大镜显示指针处的像素、坐标和颜色，按 `C` 复制颜色。
- 按 `M` 给选区里的内容打码。马赛克由随机色块组成，不保留原内容的排布。
- 选中整个窗口时，截图保留透明圆角，不会带上窗口后面的内容。

**贴图**

- 按 `T` 把选区贴在原来的位置，并始终位于其他窗口之上。
- 滚轮缩放，范围 25%–500%，放大到 200% 起保持像素锐利。按住 `Option` 滚动调整不透明度。
- 双击关闭贴图。复制、保存等操作在右键菜单里。

**复制与保存**

- 复制是无损的。可以保存为 PNG、JPEG 或 TIFF，带有 sRGB 标记和 Retina 分辨率信息。超出 sRGB 的广色域（Display P3）颜色会被裁剪到 sRGB。

## 快捷键

| 场景 | 按键 | 操作 |
| --- | --- | --- |
| 任意应用 | `F1`（可更换） | 截图 |
| 截图中 | 单击 | 选中自动框出的区域 |
| 截图中 | `Tab` / `Shift+Tab` / 滚轮 | 切换到更大或更小的区域 |
| 截图中 | 方向键 / `WASD` | 移动选区 1 pt（`Option`：1 像素，`Shift`：调整大小） |
| 截图中 | `⌘A` | 选中整个屏幕 |
| 截图中 | `C` | 复制颜色（`Shift` 在 `#RRGGBB` 与 `RGB` 之间切换） |
| 截图中 | `M` / `⌘Z` | 打码 / 撤销打码 |
| 截图中 | `Enter` / `⌘C` / 双击 | 复制 |
| 截图中 | `T` / `F3` | 贴图 |
| 截图中 | `⌘S` | 保存 |
| 截图中 | `Esc` / 右键 | 先清除选区，再退出 |
| 贴图 | 拖动 / 滚轮 / `Option` + 滚轮 | 移动 / 缩放 / 不透明度 |
| 贴图 | `+` / `-` / `0` | 放大 / 缩小 / 实际大小 |
| 贴图 | `⌘C` / `⌘S` | 复制 / 保存 |
| 贴图 | `Esc` / `⌘W` / 双击 | 关闭 |

刚贴出的图要先点一下，才会响应键盘。

## 与 Snipaste 对比

在同一台 Mac（Apple M5，macOS 27.4，2940×1912，60 Hz）上测得的中位数，测于 2026-12-22，略早于 0.2.0。方法、局限和原始数据见[完整报告](docs/benchmarks/2026-12-22-reworked/README.md)。

| | Pixpaste | Snipaste 2.11.3 |
| --- | ---: | ---: |
| 快捷键到截图窗口出现，间隔 1–2 秒 | 74 ms | **71 ms** |
| 快捷键到截图窗口出现，连续截图 | **53 ms** | 72 ms |
| 复制 640×400 pt | **16 ms** | 35 ms |
| 复制全屏 | **50 ms** | 207 ms |
| 保存全屏 PNG | **56 ms** | 118 ms |
| 创建贴图 | 43 ms | **34 ms** |
| 刚启动时的内存 | **15 MB** | 39 MB |
| 连续截图 20 次、静置 30 秒后的内存 | **51 MB** | 143 MB |

## 已知限制

- 只在 macOS 27、单显示器上实机用过。多显示器、混合缩放比例和更早的 macOS 尚未在实机上验证。
- Snipaste 的默认快捷键也是 `F1`，同时运行时请改掉其中一个。

## 构建

需要 Rust 和 [`huacnlee/cargo`](https://github.com/huacnlee/cargo) 版的 Cargo（`cargo -V` 会显示它的名字），打包应用还需要 [NSH CLI](https://nsh.dev)。本仓库的规矩见 [`AGENTS.md`](AGENTS.md)。

```sh
# 单元测试和无界面的 UI 测试
cargo test --workspace

# 运行
cargo run --release

# 打包应用；用固定的证书签名，重新打包后权限才不会失效
nsh package --target macos --sign "Apple Development"

# 性能测试
cargo run --release -p pixpaste-core --example bench_core
cargo run --release -- --bench-capture
```

## 文档

- [`ARCHITECTURE.md`](ARCHITECTURE.md)：结构、自动识别与显示器处理
- [`DESIGN.md`](DESIGN.md)：设计变量、组件、动效与键盘操作
- [`BENCHMARKS.md`](BENCHMARKS.md)：性能的测量方法

仓库自己的代码不含 `unsafe`，由 `unsafe_code = "forbid"` 保证。

## 许可证

MIT，见 [`LICENSE`](LICENSE)。
