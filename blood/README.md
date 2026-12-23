# Pixpaste 的 Blood 版

用 [Blood](https://blood-lang.org/) 0.0.19 重写的 Pixpaste，只在分支 `experiment/blood-rewrite` 上，用来和 Rust / NSH 版比较性能。

- `core/`：几何、选区、边缘检测、马赛克、编码。不调用系统接口，对应 `crates/pixpaste-core`。
- `app/`：截屏、浮层、贴图、菜单栏和设置，直接调用系统接口。没有应用内更新。
- `bench/`：与 Rust 版逐项核对，并测量两边的耗时。

## 命令

```bash
export PATH="$HOME/.blood/bin:$PATH"
cd blood
blood check app core bench
blood test
```

与 Rust 版核对：两个程序对同一批随机输入各打印约 6.4 万行，应当逐字节相同。

```bash
cd blood && mkdir -p build && blood build dump.main -o build/dump && build/dump > build/blood.txt
cargo run --release -p pixpaste-core --example dump_core > blood/build/rust.txt
cmp blood/build/blood.txt blood/build/rust.txt
```

打包并打开。`io.pixpaste.blood` 要单独授予「屏幕录制」权限，与正式版互不影响：

```bash
blood/package.sh && open "blood/build/Pixpaste Blood.app"
```

性能对比见 [2026-12-23 的报告](../docs/benchmarks/2026-12-23-blood/README.md)。
