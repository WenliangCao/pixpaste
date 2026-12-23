"""Prints the medians of a run of run.sh: python3 summary.py DATA_DIR"""
import json, pathlib, statistics as st, sys
d = pathlib.Path(sys.argv[1])
def rows(name): return [json.loads(l) for l in open(d / f"{name}.jsonl")]
def line(what, pick):
    out = []
    for app in ("rust", "blood"):
        v = sorted(x for x in pick(app) if x is not None and x >= 0)
        out.append(f"{st.median(v):9.1f} [{v[0]:.1f}–{v[-1]:.1f}] n={len(v)}" if v else "-")
    print(f"{what:42} rust {out[0]:34} blood {out[1]}")
S, C, M, T = rows("startup"), rows("capture"), rows("smooth"), rows("stress")
for name in ("startup", "capture", "smooth", "stress"):
    bad = [r for r in rows(name) if r["kind"] == "error"]
    if bad: print(name, "errors:", bad)
for k in ("hotkey_ready_ms", "first_overlay_ms", "cpu_to_ready_ms", "footprint_at_ready_mb"):
    # Without a press that arrived before the app was ready, the moment it was is not known.
    known = lambda r: k == "first_overlay_ms" or r["presses_leaked"] > 0
    line("startup " + k, lambda a: [r[k] for r in S if r.get("app") == a and known(r)])
line("all hotkey_to_window_ms", lambda a: [r["hotkey_to_window_ms"] for r in C if r.get("app") == a and r["run"] > 0])
line("first hotkey_to_window_ms", lambda a: [r["hotkey_to_window_ms"] for r in C if r.get("app") == a and r["run"] == 0 and r["action"] == "copy" and r["size"] != "full"])
for action, key in (("copy", "copy_ready_ms"), ("save", "save_ms"), ("pin", "pin_ms")):
    for size in ("640x400", "full"):
        w = lambda a, k: [r.get(k) for r in C if r.get("app") == a and r["action"] == action and r["size"] == size and r["run"] > 0]
        if w("rust", key):
            for k in (key, "close_ms", "cpu_ms", "energy_mj", "file_kib"):
                if any(x is not None for x in w("rust", k)): line(f"{action} {size} {k}", lambda a: w(a, k))
for k in ("drag_cpu_ms", "drag_gpu_ms", "drag_energy_mj"):
    line("2 s drag " + k, lambda a: [r[k] for r in M if r.get("app") == a])
for a in ("rust", "blood"):
    print("stress", a, [(r["i"], round(r["footprint_mb"], 1), r["threads"]) for r in T if r["kind"] == "stress_state" and r["app"] == a])
    print("peak", a, max(r["footprint_peak_mb"] for r in T if r["kind"] == "stress_state" and r["app"] == a))
ops = {}
for l in open(d / "ops.tsv"):
    app, _, name, median, _ = l.rstrip("\n").split("\t")
    ops.setdefault(name, {}).setdefault(app, []).append(float(median))
for name, by in ops.items():
    print(f"{name:42}", "  ".join(f"{a} {st.median(v):.1f}" for a, v in sorted(by.items(), reverse=True)))
