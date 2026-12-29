"""Independent guest boots, paired at the boot (not batch) level."""
import json
import math
import os
import platform
import random
import re
import shlex
import subprocess
import sys
import tempfile
from pathlib import Path
from statistics import median

import compare
import oracle
import qemu

ROOT = Path("build/clock-bd")
JOBS = ("empty", "raw", "replay", "fallback", "live")
SEED = 49420
PAIRS = 10
RESAMPLES = 10000


def percentile(xs, p):
    return sorted(xs)[math.ceil(p*len(xs))-1]


def stats(xs):
    return dict(n=len(xs), median=median(xs), p95=percentile(xs, .95),
                low=min(xs), high=max(xs))


def decide(boots):
    def series(key, job="live", field="median"):
        return [pair[key][job][field] for pair in boots]

    def reductions(job="live", field="median", other="D"):
        return [100*(b-d)/b for b, d in zip(series("B", job, field), series(other, job, field))]

    gains = reductions()
    rng = random.Random(SEED)
    samples = [median(rng.choices(gains, k=len(gains))) for _ in range(RESAMPLES)]
    lo, hi = [percentile(samples, p) for p in (.025, .975)]
    noise = {j: median(map(abs, reductions(j, other="repeat"))) for j in JOBS}
    regress = {}
    for job, field in [("live", "p95"), ("fallback", "median")]:
        regress[job] = 100*(median(series("D", job, field))/median(series("B", job, field))-1)
    wins = sum(g > 0 for g in gains)
    gates = dict(gain=median(gains) >= 5, wins=wins >= .8*len(gains),
                 uncertainty=lo > noise["live"], tail=regress["live"] <= 3,
                 fallback=regress["fallback"] <= 3)
    return dict(gates=gates, timing_pass=all(gates.values()), gains=gains, median=median(gains),
                ci=[lo, hi], noise=noise, regress=regress, wins=wins)


def record(cmd):
    with (out / "commands.txt").open("a") as f:
        print(shlex.join(map(str, cmd)), file=f)
    return cmd


def run(*args):
    return subprocess.check_output(record(args), text=True, timeout=180)


def validate():
    binary = out / "oracle"
    run("rustc", "--edition=2024", "--cfg", "test", "-C", "opt-level=s",
        "-C", "overflow-checks=yes", "tests/clock_oracle.rs", "-o", binary)
    fixtures = [(f, 64) for f in (1000000, 19200000, 24000000, 62500000, 100000000,
                                 123456789, 999999999, 1000000000, 1000000001, 2**32-1)]
    fixtures += [(62500000+i, 56) for i in (-1, 0, 1)]
    fixtures += [(100000000+i, 64) for i in (-1, 1)]
    return [oracle.verify(binary, *f) for f in fixtures]


def build(arch, board, variant, tools, bench):
    directory = out / arch / (variant + ("-bench" if bench else ""))
    flags = ["clock-d"] if variant == "D" else []
    if bench:
        flags.append("clock-bd")
    cargo = "--features=" + ",".join(flags) if flags else ""
    log = run("make", f"ARCH={arch}", f"PLATFORM={board}", f"BUILD_DIR={directory}",
              f"MODE={6 if bench else 0}", f"CARGO_FLAGS={cargo}")
    (directory / "build.log").write_text(log)
    elf = directory / "kernel.elf"
    asm = run(tools / "llvm-objdump", "-d", "--demangle", elf)
    (directory / "asm.txt").write_text(asm)
    headers = run(tools / "llvm-objdump", "-h", elf)
    sizes = {k: int(v, 16) for k, v in re.findall(r"\s+(\.text|\.rodata)\s+([\da-fA-F]+)", headers)}
    assert len(sizes) == 2, headers
    return directory, sizes


def boot(directory, arm, log, expected):
    trace = compare.guest(directory, arm, marker="BD DONE\n", log=log, recorder=record)
    hz = qemu.clock_record(trace, arm)
    assert hz and hz == expected
    values = {j: [] for j in JOBS}
    irqs = {j: 0 for j in JOBS}
    for line in trace.splitlines():
        if not line.startswith("BD ") or line == "BD DONE":
            continue
        index, batch, n, dt, irq, checksum = map(int, line.split()[1:])
        job = JOBS[index]
        assert n == 4096 and dt > 1 and batch == len(values[job])+1
        if job in ("replay", "fallback"):
            f = hz if job == "replay" else 24000000
            raw = [6700, 159437, 4400, 271187, 9600, 233125, 5000, 4400]
            assert checksum == sum(x*oracle.N//f for x in raw)*(n//len(raw))
        values[job].append(dt*oracle.N/(hz*n))
        irqs[job] += irq
    assert all(len(v) == 30 for v in values.values())
    return {j: dict(**stats(v), irqs=irqs[j]) for j, v in values.items()}


def main():
    host = re.search(r"host: (.*)", run("rustc", "-vV"))[1]
    tools = Path(run("rustc", "--print", "sysroot").strip()) / "lib/rustlib" / host / "bin"
    report = dict(revision=run("git", "rev-parse", "HEAD").strip(), host=platform.platform(),
                  rust=run("rustc", "-Vv"), seed=SEED, resamples=RESAMPLES, path=str(out),
                  oracle=validate())
    summary = ["# B vs D: guest virtual ns/op", "",
               "make clock-compare-bd; see commands.txt and serial logs in " + str(out),
               f"Seed {SEED}, {RESAMPLES} paired bootstrap resamples. "
               "30 x 4096 per boot. Median of boot medians and p95s; full batch range.", "",
               f"Oracle: {sum(x['cases'] for x in report['oracle'])} cases passed."]
    for arch, board, hz in [("x86", "pc", 100000000), ("arm64", "qemu_virt", 62500000)]:
        arm = arch == "arm64"
        sizes, images, boots = {}, {}, []
        for v in ("B", "D"):
            _, sizes[v] = build(arch, board, v, tools, False)
            images[v], _ = build(arch, board, v, tools, True)
        for i in range(PAIRS):
            pair = {}
            for v in (("B", "D", "repeat") if i%2 == 0 else ("D", "B", "repeat")):
                image = images["B" if v == "repeat" else v]
                pair[v] = boot(image, arm, out / arch / f"{i}-{v}.log", hz)
            boots.append(pair)
            print(arch, i+1, flush=True)
        decision = decide(boots)
        report[arch] = dict(boots=boots, decision=decision, hz=hz, sizes=sizes,
                            qemu=run("qemu-system-"+("aarch64" if arm else "i386"), "--version"))
        summary += ["", f"## {arch} {hz} Hz", "", str(sizes), "", str(decision), "",
                    "job|image|median|p95|min|max", "---|---|---|---|---|---"]
        for j in JOBS:
            for v in ("B", "D", "repeat"):
                xs = [p[v][j] for p in boots]
                summary.append(f"{j}|{v}|{median(x['median'] for x in xs):.2f}|"
                               f"{median(x['p95'] for x in xs):.2f}|"
                               f"{min(x['low'] for x in xs):.2f}|{max(x['high'] for x in xs):.2f}")
        summary += ["", "Live boot medians B / D / B repeat:", ""]
        for p in boots:
            summary.append("- " + " / ".join(f"{p[v]['live']['median']:.2f}" for v in ("B","D","repeat")))
    for name, data in [("results.json", json.dumps(report, indent=2)), ("summary.md", "\n".join(summary))]:
        for path in (out, ROOT):
            (path / name).write_text(data+"\n")
    print(ROOT / "summary.md")


if __name__ == "__main__":
    ROOT.mkdir(parents=True, exist_ok=True)
    out = Path(tempfile.mkdtemp(dir=str(ROOT), prefix="run-")).resolve().relative_to(Path.cwd().resolve())
    os.environ["CARGO_TARGET_DIR"] = str(out.absolute() / "target")
    if sys.argv[1:] == ["--check"]:
        print(sum(x["cases"] for x in validate()), "oracle cases passed")
    else:
        main()
