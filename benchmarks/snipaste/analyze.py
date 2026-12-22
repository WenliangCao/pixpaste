"""Statistics and charts of a run: python3 analyze.py DATA_DIR OUT_DIR (needs numpy, matplotlib).

Writes OUT_DIR/summary.md, OUT_DIR/summary.json and the charts. Runs the user disturbed were
never written; nothing else is left out. The first capture after a launch is reported apart.
"""

import json
import sys
from collections import defaultdict
from pathlib import Path

import matplotlib

matplotlib.use("Agg")
import matplotlib.pyplot as plt
import numpy as np

DATA, OUT = Path(sys.argv[1]), Path(sys.argv[2])
OUT.mkdir(parents=True, exist_ok=True)
APPS = ["pixpaste", "snipaste"]
NAME = {"pixpaste": "Pixpaste 0.1.0", "snipaste": "Snipaste 2.11.3"}
COLOR = {"pixpaste": "#257de0", "snipaste": "#f47230"}
INK, SOFT, GRID = "#191919", "#666666", "#e6e6e6"
plt.rcParams.update({
    "figure.facecolor": "#ffffff", "axes.facecolor": "#ffffff", "font.size": 11, "text.color": INK,
    "axes.edgecolor": GRID, "axes.labelcolor": SOFT, "xtick.color": SOFT, "ytick.color": SOFT,
    "axes.spines.top": False, "axes.spines.right": False, "axes.grid": True, "axes.grid.axis": "y",
    "grid.color": GRID, "grid.linewidth": 0.8, "axes.axisbelow": True, "axes.titlesize": 13,
    "axes.titleweight": "bold", "axes.titlelocation": "left", "legend.frameon": False,
})


def load(name):
    path = DATA / f"{name}.jsonl"
    return [json.loads(line) for line in path.open()] if path.exists() else []


def stats(values):
    v = np.array([x for x in values if x is not None and x >= 0], float)
    if not len(v):
        return None
    q = lambda p: float(np.percentile(v, p))
    return {"n": len(v), "median": q(50), "p95": q(95), "p99": q(99), "min": float(v.min()), "max": float(v.max()),
            "iqr": q(75) - q(25), "mean": float(v.mean()), "sd": float(v.std(ddof=1)) if len(v) > 1 else 0.0}


summary, lines = {}, []


def table(title, rows, unit="ms"):
    """rows: (label, {app: values}). P99 is left out below 100 samples."""
    lines.append(f"\n### {title}\n")
    lines.append(f"| 指标（{unit}） | 应用 | n | 中位数 | P95 | P99 | 最小–最大 | IQR |")
    lines.append("| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |")
    for label, by_app in rows:
        for app in APPS:
            s = stats(by_app.get(app, []))
            if not s:
                continue
            summary.setdefault(title, {}).setdefault(label, {})[app] = s
            p99 = f"{s['p99']:.1f}" if s["n"] >= 100 else "–"
            lines.append(f"| {label} | {app} | {s['n']} | **{s['median']:.1f}** | {s['p95']:.1f} | {p99} | "
                         f"{s['min']:.1f}–{s['max']:.1f} | {s['iqr']:.1f} |")


def by_app(rows, key, where=lambda r: True):
    out = defaultdict(list)
    for r in rows:
        if key in r and where(r):
            v = r[key]
            out[r["app"]].extend(v if isinstance(v, list) else [v])
    return out


def save(fig, name):
    fig.tight_layout()
    fig.savefig(OUT / f"{name}.png", dpi=150)
    plt.close(fig)


# Startup
startup = [r for r in load("startup") if r["kind"] == "startup"]
rows = []
for cold, label in [(False, "热启动"), (True, "近似冷启动")]:
    at = lambda r, cold=cold: r["cold"] == cold
    rows += [(f"{label}：启动 → 快捷键可用", by_app(startup, "hotkey_ready_ms", at)),
             (f"{label}：启动 → 首个截图界面", by_app(startup, "first_overlay_ms", at)),
             (f"{label}：可用前的 CPU 时间", by_app(startup, "cpu_to_ready_ms", at))]
table("启动", rows)
table("启动：内存与磁盘", [("可用时的 footprint", by_app(startup, "footprint_at_ready_mb")),
                    ("冷启动读盘", by_app(startup, "disk_read_mb", lambda r: r["cold"]))], "MB")

# Captures
captures = [r for r in load("capture") if r["kind"] == "capture"]
warm = lambda r: r["run"] > 0
table("触发截图", [("快捷键 → 窗口出现（启动后首次）", by_app(captures, "hotkey_to_window_ms", lambda r: r["run"] == 0)),
              ("快捷键 → 窗口出现（之后各次）", by_app(captures, "hotkey_to_window_ms", warm)),
              ("取消 → 窗口消失", by_app(captures, "close_ms", lambda r: r["action"] == "cancel"))])
smooth = [r for r in load("smooth") if r["kind"] == "smooth"]
moves = [r for r in load("smooth") if r["kind"] == "pin_move"]


def intervals(rows, key):
    out = defaultdict(list)
    for r in rows:
        out[r["app"]].extend(np.diff(r[key]).tolist())
    return out


table("屏幕上看到的（显示帧时间戳）", [
    ("快捷键 → 第一帧（启动后首次）", by_app(smooth, "hotkey_to_frame_ms", lambda r: r["run"] == 0)),
    ("快捷键 → 第一帧（之后各次）", by_app(smooth, "hotkey_to_frame_ms", warm)),
    ("快捷键 → 画面稳定（之后各次）", by_app(smooth, "hotkey_to_settled_ms", warm)),
    ("指针移动 → 画面首次变化", by_app(smooth, "pointer_reaction_ms")),
    ("指针移动 → 新窗口被框选", by_app(smooth, "highlight_ms")),
    ("拖动选区：帧间隔", intervals(smooth, "drag_frame_times_ms")),
    ("拖动贴图：帧间隔", intervals(moves, "frame_times_ms")),
    ("拖动选区 2 s：CPU 时间", by_app(smooth, "drag_cpu_ms")),
    ("拖动贴图 2 s：CPU 时间", by_app(moves, "cpu_ms"))])
late = {}
for app, v in intervals(smooth, "drag_frame_times_ms").items():
    v = np.array(v)
    late[app] = {"fps": 1000 / v.mean(), "late_share": float((v > 25).mean())}
summary["drag"] = late
lines.append("\n拖动选区时的平均帧率与超过 1.5 个刷新周期的帧占比：" + "；".join(
    f"{a} {late[a]['fps']:.1f} fps、{late[a]['late_share'] * 100:.1f}%" for a in APPS if a in late))

sizes = ["200x125", "640x400", "1280x800", "full"]
table("复制与保存", [(f"复制 {s}：按键 → 图片可读", by_app(captures, "copy_ready_ms", lambda r, s=s: warm(r) and r["size"] == s))
               for s in sizes] +
      [(f"保存 {s}：按键 → 文件完整", by_app(captures, "save_ms", lambda r, s=s: warm(r) and r["size"] == s))
       for s in ["640x400", "full"]] +
      [("贴图：按键 → 窗口出现", by_app(captures, "pin_ms", warm))])
table("单次「截图 → 复制」的开销（640x400）", [("CPU 时间", by_app(captures, "cpu_ms", lambda r: warm(r) and r["action"] == "copy" and r["size"] == "640x400"))])
table("单次「截图 → 复制」的能耗（640x400）", [("内核记账能耗", by_app(captures, "energy_mj", lambda r: warm(r) and r["action"] == "copy" and r["size"] == "640x400"))], "mJ")
table("保存的文件大小", [(s, by_app(captures, "file_kib", lambda r, s=s: r["size"] == s)) for s in ["640x400", "full"]], "KiB")

# Pins
pins = load("pins")
state = [r for r in pins if r["kind"] == "pins"]
if state:
    lines.append("\n### 多张贴图时的 footprint（MB）\n")
    stages = ["before"] + [f"{n}" for n in (1, 2, 5)] + ["closed_1s", "closed_5s", "closed_15s"]
    lines.append("| 应用 | 截图前 | 1 张 | 2 张 | 5 张 | 全关 1 s | 5 s | 15 s |")
    lines.append("| --- |" + " ---: |" * len(stages))
    for app in APPS:
        cells = {(str(r["open"]) if r["stage"] == "open" else r["stage"]): r["footprint_mb"] for r in state if r["app"] == app}
        lines.append(f"| {app} | " + " | ".join(f"{cells[s]:.0f}" if s in cells else "–" for s in stages) + " |")
        summary.setdefault("pins", {})[app] = cells
    table("关闭贴图", [("点击后按 Esc → 窗口消失", by_app([r for r in pins if r["kind"] == "pin_close"], "close_ms"))])

# Lifecycle
life = [r for r in load("lifecycle") if r["kind"] == "lifecycle"]
if life:
    fig, axes = plt.subplots(1, 2, figsize=(11, 4), sharey=True)
    for ax, app in zip(axes, APPS):
        runs = [r for r in life if r["app"] == app]
        for r in runs:
            s = np.array(r["series"])
            ax.plot(s[:, 0] / 1000, s[:, 1], color=COLOR[app], lw=1.4, alpha=0.3 + 0.2 * r["run"])
        ax.set_title(NAME[app])
        ax.set_xlabel("Seconds from the shortcut")
        for r in {r["run"]: r for r in runs}.values():
            ax.annotate(f"capture {r['run'] + 1}", (15.2, r["series"][-1][1]), color=SOFT, fontsize=9, va="bottom", ha="right")
    axes[0].set_ylabel("Physical footprint, MB")
    axes[0].set_ylim(0)
    save(fig, "lifecycle")
    rows = []
    for key, pick in [("截图前", lambda s, r: s[s[:, 0] < 0, 1][-1]), ("过程峰值", lambda s, r: s[:, 1].max()),
                      ("关闭后 1 s", lambda s, r: s[s[:, 0] < r["closed_ms"] + 1000, 1][-1]), ("关闭后 15 s", lambda s, r: s[-1, 1])]:
        for run in sorted({r["run"] for r in life}):
            values = defaultdict(list)
            for r in life:
                if r["run"] == run:
                    values[r["app"]].append(float(pick(np.array(r["series"]), r)))
            rows.append((f"{key}（第 {run + 1} 次截图）", values))
    table("单次截图的 footprint", rows, "MB")
    table("系统截图服务 replayd 的 CPU", [("每次截图", by_app(life, "replayd_cpu_ms"))])

# Stress
stress = [r for r in load("stress") if r["kind"] == "stress"]
if stress:
    last = max(r["i"] for r in stress)
    fig, ax = plt.subplots(figsize=(11, 4.2))
    for app in APPS:
        r = [x for x in stress if x["app"] == app]
        ax.plot([x["i"] for x in r], [x["footprint_after_mb"] for x in r], color=COLOR[app], lw=2, marker="o", ms=5, label=NAME[app])
    ax.set(xlabel="Captures since launch", ylabel="Physical footprint after the capture, MB", title=f"Memory over {last} captures in a row")
    ax.set_ylim(0)
    ax.legend(loc="center right")
    save(fig, "stress_memory")
    fig, ax = plt.subplots(figsize=(11, 4.2))
    for app in APPS:
        r = sorted((x for x in stress if x["app"] == app), key=lambda x: x["i"])
        ax.plot([x["i"] for x in r], [x["hotkey_to_window_ms"] for x in r], "o-", ms=5, lw=2, color=COLOR[app], label=NAME[app])
    ax.set(xlabel="Captures since launch", ylabel="Shortcut to window, ms", title=f"Latency over {last} captures in a row")
    ax.set_ylim(0, np.percentile([x["hotkey_to_window_ms"] for x in stress], 99.5) * 1.15)
    ax.legend(loc="upper right")
    save(fig, "stress_latency")
    block = lambda lo, hi: (lambda r: lo <= r["i"] <= hi)
    spans = [(2, last // 2), (last // 2 + 1, last)]
    table("压测：快捷键 → 窗口", [(f"第 {a}–{b} 次", by_app(stress, "hotkey_to_window_ms", block(a, b))) for a, b in spans])
    table("压测：按键 → 剪贴板更新", [(f"第 {a}–{b} 次", by_app(stress, "copy_ms", block(a, b))) for a, b in spans])
    table("压测：每次的 CPU 时间", [(f"第 {a}–{b} 次", by_app(stress, "cpu_ms", block(a, b))) for a, b in spans])
    lines.append("\n### 压测：资源随次数变化\n")
    lines.append("| 应用 | 第几次 | footprint MB | 峰值 MB | 线程 | 文件描述符 | 累计 CPU s | 累计写盘 MB |")
    lines.append("| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |")
    for r in load("stress"):
        if r["kind"] == "stress_state" and r["i"] in (0, 10, last, last + 1, last + 10, last + 30):
            label = str(r["i"]) if r["i"] <= last else f"结束后 {r['i'] - last} s"
            lines.append(f"| {r['app']} | {label} | {r['footprint_mb']:.0f} | {r['footprint_peak_mb']:.0f} | {r['threads']} | "
                         f"{r['fds']} | {r['cpu_ms'] / 1000:.1f} | {r['disk_write_mb']:.0f} |")
            summary.setdefault("stress_state", {}).setdefault(r["app"], {})[r["i"]] = {
                k: r[k] for k in ("footprint_mb", "footprint_peak_mb", "threads", "fds", "cpu_ms", "disk_write_mb", "energy_mj")}

# Idle
idle = [r for r in load("idle") if r["kind"] == "idle"]
if idle:
    lines.append("\n### 空闲（启动后从未截图）\n")
    lines.append("| 应用 | 时长 s | footprint MB | RSS MB | CPU ms/min | 唤醒/min | 其中从空闲唤醒 CPU/min | 能耗 mJ/min | 线程 | 文件描述符 |")
    lines.append("| --- |" + " ---: |" * 9)
    for app in APPS:
        r = [x for x in idle if x["app"] == app]
        minutes = (r[-1]["t_s"] - r[0]["t_s"]) / 60
        d = lambda k: (r[-1][k] - r[0][k]) / minutes
        row = {"seconds": minutes * 60, "footprint_mb": np.median([x["footprint_mb"] for x in r]), "rss_mb": np.median([x["rss_mb"] for x in r]),
               "cpu_ms_min": d("cpu_ms"), "wakeups_min": d("wakeups_interrupt"), "idle_wakeups_min": d("wakeups_idle"),
               "energy_mj_min": d("energy_mj"), "threads": r[-1]["threads"], "fds": r[-1]["fds"]}
        summary.setdefault("idle", {})[app] = row
        lines.append(f"| {app} | " + " | ".join(f"{v:.1f}" if isinstance(v, float) else str(v) for v in row.values()) + " |")

# What the system needs
floor = load("floor")
if floor:
    lines.append("\n### 系统接口本身的耗时（ms，去掉第一次）\n\n| 接口 | 中位数 | P95 |\n| --- | ---: | ---: |")
    for key in ["sck_content_ms", "cg_window_list_ms", "sck_image_ms", "sck_buffer_ms", "to_srgb_rgba_ms"]:
        s = stats([r[key] for r in floor if r["run"] > 0])
        summary.setdefault("floor", {})[key] = s
        lines.append(f"| `{key}` | {s['median']:.1f} | {s['p95']:.1f} |")

# Overview of latencies
if captures and smooth:
    items = [("Shortcut to first frame", by_app(smooth, "hotkey_to_frame_ms", warm)),
             ("Pointer to new window outlined", by_app(smooth, "highlight_ms")),
             ("Copy 640x400", by_app(captures, "copy_ready_ms", lambda r: warm(r) and r["size"] == "640x400")),
             ("Copy full screen", by_app(captures, "copy_ready_ms", lambda r: warm(r) and r["size"] == "full")),
             ("Save full screen", by_app(captures, "save_ms", lambda r: warm(r) and r["size"] == "full")),
             ("Pin 640x400", by_app(captures, "pin_ms", warm)),
             ("Cancel to closed", by_app(captures, "close_ms", lambda r: r["action"] == "cancel"))]
    fig, ax = plt.subplots(figsize=(11, 5.4))
    for i, (label, values) in enumerate(items):
        for k, app in enumerate(APPS):
            s = stats(values.get(app, []))
            if not s:
                continue
            y = i + (k - 0.5) * 0.36
            ax.barh(y, s["median"], height=0.32, color=COLOR[app], label=NAME[app] if i == 0 else None)
            ax.plot([s["median"], s["p95"]], [y, y], color=SOFT, lw=1.2)
            ax.text(max(s["p95"], s["median"]) + 2, y, f"{s['median']:.0f}", va="center", fontsize=10)
    ax.set_yticks(range(len(items)), [i[0] for i in items])
    ax.invert_yaxis()
    ax.grid(axis="y", visible=False)
    ax.grid(axis="x", visible=True)
    ax.set(xlabel="ms, median (thin line: to P95), less is better", title="Latencies, both apps driven by the same events")
    ax.legend(loc="upper right")
    save(fig, "latency")

errors = [r for name in ("capture", "smooth", "pins", "lifecycle", "stress", "startup") for r in load(name) if r["kind"] == "error"]
summary["errors"] = [r["what"] for r in errors]
lines.append(f"\n记录到的操作失败：{len(errors)}")
(OUT / "summary.json").write_text(json.dumps(summary, indent=1, ensure_ascii=False, default=float))
(OUT / "summary.md").write_text("\n".join(lines) + "\n")
print("\n".join(lines))
