#!/usr/bin/env python3
"""Benchmarks for dovc. Writes results/bench.json.

1. Compile time: a generated 10,000-line program, `dovc emit-c` (front end + C generation),
   reported as milliseconds per 1,000 lines (median of RUNS runs).
2. Kernels: 4 versions of each program in bench/kernels/:
     dov        NAME.dov, built with `dovc build` (its C is compiled with -O2)
     c          NAME.c, plain C without checks, `cc -std=c11 -O2`
     c_checked  NAME_checked.c, C with the same overflow, divisor and index checks as .dov, `cc -std=c11 -O2`
     rust       NAME.rs, `rustc -C opt-level=2 -C overflow-checks=on`
   Each version runs once without a clock (warm-up). Then there are RUNS rounds (default 30).
   Each round runs dov, c, c_checked, rust in that order, so a slow period of the machine
   touches all 4. Every output must match. The time is wall time and includes process start.
   Each round also runs empty.c, a C program that does nothing: its time is the process start.

Fields for each kernel:
  dov_ms, c_ms, c_checked_ms, rust_ms   median time
  ratio                                 dov_ms / c_ms
  ratios                                median ratio to plain C for dov, c_checked and rust
  ratio_ci95                            95% percentile bootstrap interval for each of these ratios:
                                        2,000 resamples of whole rounds, seed 777
  empty_ms                              median time of empty.c
  net_ratios, net_ratio_ci95            the same ratios after empty_ms is subtracted from both times,
                                        so process start does not hide a part of the difference
  raw_ms                                every sample, in round order
  peak_kb                               largest peak resident memory of all rounds, from os.wait4.
                                        On Linux a child can report the peak of the Python parent,
                                        so small values there are an upper limit.

.dov never frees memory and the C and Rust versions of `slices` do, so its peak_kb is not like for like.

Environment: BENCH_RUNS (default 30), BENCH_OUT (default results/bench.json), DOVC, CC, RUSTC.
Run it on an idle machine. On a Mac with an Apple chip use a native Python (`/usr/bin/python3`):
an x86_64 Python under Rosetta would build the C kernels for x86_64, so the script stops there.
"""
import json, os, platform, random, statistics, subprocess, sys, tempfile, time

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
DOVC = os.environ.get("DOVC", os.path.join(ROOT, "target", "release", "dovc"))
CC = os.environ.get("CC", "cc")
RUSTC = os.environ.get("RUSTC", "rustc")
RUNS = int(os.environ.get("BENCH_RUNS", "30"))
OUT = os.environ.get("BENCH_OUT", os.path.join(ROOT, "results", "bench.json"))
VERSIONS = ["dov", "c", "c_checked", "rust"]  # the run order in each round
RESAMPLES, SEED = 2000, 777
KERNELS = ["fib", "primes", "collatz", "slices"]


def machine():
    """OS, CPU architecture (from uname, not from the Python build) and CPU model."""
    arch = subprocess.run(["uname", "-m"], capture_output=True, text=True).stdout.strip()
    cpu = ""
    if platform.system() == "Darwin":
        cpu = subprocess.run(["sysctl", "-n", "machdep.cpu.brand_string"], capture_output=True, text=True).stdout.strip()
    elif os.path.exists("/proc/cpuinfo"):
        for line in open("/proc/cpuinfo"):
            if line.startswith("model name"):
                cpu = line.split(":", 1)[1].strip()
                break
    return f"{platform.system()} {arch} {cpu}".strip()


def timed(cmd):
    """Run cmd. Return (seconds, stdout, peak resident memory in KB)."""
    t = time.perf_counter()
    p = subprocess.Popen(cmd, stdout=subprocess.PIPE)
    out = p.stdout.read()
    _, status, usage = os.wait4(p.pid, 0)
    seconds = time.perf_counter() - t
    p.stdout.close()
    p.returncode = os.WEXITSTATUS(status) if os.WIFEXITED(status) else -os.WTERMSIG(status)
    if p.returncode != 0:
        sys.exit(f"{cmd[0]}: exit code {p.returncode}")
    # ru_maxrss is in bytes on macOS and in KB on Linux.
    peak = usage.ru_maxrss // 1024 if platform.system() == "Darwin" else usage.ru_maxrss
    return seconds, out.decode(), peak


def net_ratio(top, base, empty):
    """median(top) / median(base), after median(empty) is subtracted from both."""
    start = statistics.median(empty)
    net = statistics.median(base) - start
    if net <= 0:
        sys.exit("a plain C kernel is not slower than empty.c: use a larger kernel or an idle machine")
    return (statistics.median(top) - start) / net


def ratio_ci(top, base, empty):
    """95% percentile bootstrap interval for net_ratio, resampling whole rounds."""
    rng = random.Random(SEED)
    n = len(base)
    stats = []
    for _ in range(RESAMPLES):
        idx = [rng.randrange(n) for _ in range(n)]
        stats.append(net_ratio(*([x[i] for i in idx] for x in (top, base, empty))))
    stats.sort()
    cut = RESAMPLES * 25 // 1000
    return [round(stats[cut], 3), round(stats[RESAMPLES - 1 - cut], 3)]


def synthetic(lines_target):
    parts = ["struct P { x: i64, y: i64 }\n\n"]
    n = 0
    i = 0
    while sum(p.count("\n") for p in parts) < lines_target:
        parts.append(
            f"fn f{i}(a: i64, b: i64) -> i64 {{\n"
            f"    var s = a;\n"
            f"    var k = 0;\n"
            f"    while k < b {{\n"
            f"        s = s + k * {i % 7 + 1};\n"
            f"        k = k + 1;\n"
            f"    }}\n"
            f"    let p = P {{ x: s, y: b }};\n"
            f"    if p.x > p.y {{\n"
            f"        return p.x - p.y;\n"
            f"    }}\n"
            f"    return p.y;\n"
            f"}}\n\n"
        )
        i += 1
    n = i
    parts.append("fn main() {\n    var t = 0;\n")
    for j in range(0, n, max(1, n // 50)):
        parts.append(f"    t = t + f{j}(1, 2);\n")
    parts.append("    print(t);\n}\n")
    return "".join(parts)


def compile_time(tmp):
    src = synthetic(10000)
    lines = src.count("\n")
    path = os.path.join(tmp, "big.dov")
    with open(path, "w") as f:
        f.write(src)
    times = [timed([DOVC, "emit-c", path])[0] for _ in range(RUNS)]
    ms = statistics.median(times) * 1000
    return {"lines": lines, "emit_c_ms": round(ms, 1), "ms_per_1k_lines": round(ms * 1000 / lines, 2)}


def build(tmp, name):
    src = os.path.join(ROOT, "bench", "kernels", name)
    exe = {v: os.path.join(tmp, f"{name}_{v}") for v in VERSIONS + ["empty"]}
    for cmd in (
        [DOVC, "build", src + ".dov", "-o", exe["dov"]],
        [CC, "-std=c11", "-O2", "-o", exe["c"], src + ".c"],
        [CC, "-std=c11", "-O2", "-o", exe["empty"], os.path.join(ROOT, "bench", "kernels", "empty.c")],
        [CC, "-std=c11", "-O2", "-o", exe["c_checked"], src + "_checked.c"],
        [RUSTC, "--edition", "2021", "-C", "opt-level=2", "-C", "overflow-checks=on", "-o", exe["rust"], src + ".rs"],
    ):
        subprocess.run(cmd, check=True)
    return exe


def kernel(tmp, name):
    exe = build(tmp, name)
    want = timed([exe["c"]])[1]
    raw = {v: [] for v in VERSIONS + ["empty"]}
    peak = {v: 0 for v in VERSIONS}
    for r in range(-1, RUNS):  # round -1 is the warm-up
        for v in VERSIONS:
            seconds, out, kb = timed([exe[v]])
            if out != want:
                sys.exit(f"{name}: outputs differ: {v} {out!r} vs c {want!r}")
            if r >= 0:
                raw[v].append(round(seconds * 1000, 3))
                peak[v] = max(peak[v], kb)
        seconds = timed([exe["empty"]])[0]
        if r >= 0:
            raw["empty"].append(round(seconds * 1000, 3))
    med = {v: statistics.median(raw[v]) for v in VERSIONS}
    others = [v for v in VERSIONS if v != "c"]
    res = {f"{v}_ms": round(med[v], 1) for v in VERSIONS}
    res["ratio"] = round(med["dov"] / med["c"], 2)
    res["ratios"] = {v: round(med[v] / med["c"], 3) for v in others}
    res["ratio_ci95"] = {v: ratio_ci(raw[v], raw["c"], [0] * RUNS) for v in others}
    res["empty_ms"] = round(statistics.median(raw["empty"]), 1)
    res["net_ratios"] = {v: round(net_ratio(raw[v], raw["c"], raw["empty"]), 3) for v in others}
    res["net_ratio_ci95"] = {v: ratio_ci(raw[v], raw["c"], raw["empty"]) for v in others}
    res["peak_kb"] = peak
    res["output"] = want.strip()
    res["raw_ms"] = raw
    return res


def first_line(*cmd):
    return subprocess.run(cmd, check=True, capture_output=True, text=True).stdout.splitlines()[0]


def rosetta():
    r = subprocess.run(["sysctl", "-n", "sysctl.proc_translated"], capture_output=True, text=True)
    return r.stdout.strip() == "1"


def main():
    if RUNS < 1:
        sys.exit("BENCH_RUNS must be 1 or more")
    if platform.system() == "Darwin" and rosetta():
        sys.exit("this Python runs under Rosetta; use a native one: /usr/bin/python3 bench/run.py")
    with tempfile.TemporaryDirectory() as tmp:
        res = {
            "runs": RUNS,
            "versions": VERSIONS,
            "bootstrap": {"resamples": RESAMPLES, "seed": SEED, "interval": 0.95, "unit": "round"},
            "compile": compile_time(tmp),
            "kernels": {k: kernel(tmp, k) for k in KERNELS},
            "cc": first_line(CC, "--version"),
            "rustc": first_line(RUSTC, "--version"),
            "machine": machine(),
        }
    os.makedirs(os.path.dirname(os.path.abspath(OUT)), exist_ok=True)
    with open(OUT, "w") as f:
        json.dump(res, f, indent=2)
        f.write("\n")
    for k in res["kernels"].values():
        del k["raw_ms"]  # too long for the terminal; the file has it
    print(json.dumps(res, indent=2))


if __name__ == "__main__":
    main()
