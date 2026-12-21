# Pixpaste 项目指令

本文件是项目级指令的唯一正本。`CLAUDE.md` 和 `GEMINI.md` 是指向本文件的符号链接，不要改成普通文件，也不要分开维护。

Pixpaste 是纯 Rust 的 NSH（Native Shell）macOS 截图与贴图应用。改动前先看 [ARCHITECTURE.md](ARCHITECTURE.md) 和 [DESIGN.md](DESIGN.md)。

## 规矩

1. **只用 huacnlee/cargo，不用官方 Cargo。** 每次构建、检查、测试、运行、lint 之前，先确认 `cargo -V` 的输出里有 `huacnlee/cargo`；没有就停下报告，不要绕过。直接用 `cargo`，不用 `mbx`；不设置 `--target-dir`、`CARGO_TARGET_DIR`、`build.target-dir`；不为省空间删除 `target/` 或运行 `cargo clean`。
2. **遵守 NSH 的两个 skill。** 动手前先读，不凭记忆写，不编造 API：
   - `nsh`：任何 NSH 代码、构建、测试、打包。
   - `nsh-design-guides`：任何看得见的改动，包括布局、颜色、组件、动效、文案。动手前在 `DESIGN.md` 写好 motion inventory，完工前在运行中的 APP 上逐项过 Finishing checklist，浅色和深色都要看。

   工具不支持 skill 时，直接读 `~/.claude/skills/nsh/SKILL.md` 和 `~/.claude/skills/nsh-design-guides/SKILL.md`，以及它们引用的指南。
3. **全面禁止 `unsafe`。** 本仓库自己的代码（含测试、示例和平台层）不得出现 `unsafe` 块、函数、`impl`、`extern` 或 `#[unsafe(...)]` 属性，也不得用 `allow` / `expect` 放开。需要系统能力时，用 NSH 自带的能力或提供安全接口的现成 crate；都做不到就停下来问，不要自己写 FFI。
4. **一步一 commit。** 每做完一块能单独检查的改动，跑过下面的检查就立即提交，再做下一步。不要攒到最后一起提交，不要把几件事塞进一个 commit，不带无关文件。推送、开 PR、合并要等人说。
5. **完成任务后，把 APP 打开并保持运行。** 用最新代码重新打包，退出旧实例，启动新的，确认进程活着、界面正常，然后留着让人随时查验。不要在收尾时关掉它，也不要删除正在运行的 `.app`。
6. **界面里只写用户用得上的字。** 控件只有名字，没有解说。只有不写就会用错时才加一行，例如当前路径、缺少的权限、出错原因。以下内容一律不许出现在界面里：
   - 自夸和口号，例如“轻量、原生、像素级精确”“空闲零轮询”。
   - 解释某个功能做什么、有多好。
   - 技术栈、算法、内部分层和开发阶段，例如 Rust、积分图、Tier 1、Phase 1。
   - 复述用户刚做完的操作，例如“已恢复默认设置”。
7. **如实汇报。** 没跑过、没看过、因缺权限没验证的，都要写明。

## 提交前检查

```bash
cargo -V    # 必须包含 huacnlee/cargo
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
nsh check
```

## 打开 APP

```bash
nsh package --target macos --sign "Apple Development"
pkill -f 'Pixpaste.app/Contents/MacOS/Pixpaste'
open "$PWD/.nsh/out/Pixpaste.app"
pgrep -fl 'Pixpaste.app/Contents/MacOS/Pixpaste'
```

- Pixpaste 是菜单栏应用，启动后没有窗口，也没有 Dock 图标。再执行一次 `open` 会打开偏好设置窗口。
- 截屏需要「屏幕录制」权限，由用户自己在系统设置里授予。授权后要重新打开 APP 才生效。
- 打包必须用开发证书签名，不要用 `--sign -`。临时签名每次打包都会变，之前的授权随之失效，而系统设置里的开关仍显示为打开。
- 默认快捷键是 `F1`，与 Snipaste 相同，两个应用同时运行时可能冲突。

## 已知欠账

修完一项删一项，不得新增：

- 字号散落在代码里，没有统一的字号 token，部分小于 12pt。先在 `src/ui/tokens.rs` 定好字号，再替换。
- `src/screens/settings.rs` 直接用 `nsh_base` 的 `tab` / `tabs`，应当先在 `src/ui/` 包一层。
- `DESIGN.md` 第 9 节还有未勾选的项。
