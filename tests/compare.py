"""Measure guest virtual time, not host time, cycles or energy."""
import json
import re
import shlex
import statistics
import subprocess
import time
from pathlib import Path

import oracle
import qemu

ROOT = Path("build/clock")
JOBS = ["empty", "raw", "timestamp", "setup",
        *[f"{kind}-{k}" for kind in ("poll", "replay") for k in (1, 8, 64, 1024)],
        "live", "shared", "separate"]
commands = []


def record(cmd):
    commands.append(shlex.join(map(str, cmd)))
    (ROOT / "commands.txt").write_text("\n".join(commands) + "\n")
    return cmd


def run(*cmd):
    return subprocess.check_output(record(cmd), timeout=120, text=True)


def guest(directory, arm, fallback=False, *, log=None, marker=None, recorder=record):
    log = log or directory / "serial.log"
    log.write_bytes(b"")
    cmd = (["qemu-system-aarch64", "-machine", "virt,gic-version=2", "-cpu", "cortex-a53",
            "-kernel", directory / "kernel.bin"] if arm else
           ["qemu-system-i386", "-machine", "pc,hpet=off" if fallback else "pc",
            "-cdrom", directory / "archanOS.iso"])
    cmd += ["-accel", "tcg", "-smp", "1", "-m", "128M", "-display", "none",
            "-monitor", "none", "-no-reboot", "-serial", f"file:{log}"]
    marker = marker or ("DEMO\n" if fallback else "BENCH DONE\n")
    with subprocess.Popen(recorder(cmd)) as vm:
        try:
            end = time.monotonic() + 90
            while marker not in (trace := log.read_text()):
                qemu.check_errors(trace, "normal")
                if vm.poll() is not None or time.monotonic() >= end:
                    raise RuntimeError(f"guest failed: {log}")
                time.sleep(0.05)
        finally:
            vm.kill()
    trace = log.read_text()
    qemu.check_errors(trace, "normal")
    if fallback:
        assert "CLOCK unavailable; IRQ control only\n" in trace
    return trace


def measure(trace, arm):
    hz = qemu.clock_record(trace, arm)
    assert hz
    groups = {}
    for line in trace.splitlines():
        if not line.startswith("BENCH ") or line == "BENCH DONE":
            continue
        job, batch, path, n, dt, irq, checksum, fixes = map(int, line.split()[1:])
        assert n == 4096 and dt > 1 and 1 <= batch <= 30
        groups.setdefault((job, path), []).append((batch, dt*1e9/hz/n, irq, checksum, fixes))
    rows = []
    for i, job in enumerate(JOBS):
        reference = None
        for p in range(1 if i < 2 else 3):
            data = groups.pop((i, p))
            batches, values, irqs, sums, fixes = zip(*data)
            assert batches == tuple(range(1, 31))
            if i >= 2:
                assert len(set(sums)) == 1 and (reference is None or sums == reference)
                reference = sums
            if i in (3, 12):
                assert min(sums) == n
            if i >= 13:
                assert min(sums) == n//2
            if 4 <= i < 12:
                assert 0 < min(sums) < n
            q1, median, q3 = statistics.quantiles(values, n=4, method="inclusive")
            fence = 1.5*(q3-q1)
            reads = {1: n, 12: 2*n, 13: n//8, 14: n}.get(i, 0)
            setups = n if i in (3, 12) else n//int(job.split("-")[1]) if 8 <= i < 12 else 0
            conversions = (n if i == 2 or (i >= 4 and p != 2) else 0)
            rows.append(dict(job=job, path="ABC"[p] if i >= 2 else "-", batches=len(data),
                             median=median, p95=sorted(values)[28], low=min(values), high=max(values),
                             outliers=sum(x < q1-fence or x > q3+fence for x in values),
                             irq_batches=sum(x > 0 for x in irqs), fixes=sum(fixes),
                             reads=reads, setups=setups, conversions=conversions))
    assert not groups
    return hz, rows


def main():
    ROOT.mkdir(parents=True, exist_ok=True)
    summary = ["# Guest virtual ns per operation", "",
               "30 batches of 4096; nearest rank p95, Tukey outliers retained.",
               "Reads, setups and ns conversions per batch (logical, excluding timing probes); "
               "fixes are extra B divisions across 30 batches. See serial.log for checksums.", ""]
    report = {"revision": run("git", "rev-parse", "HEAD").strip()}
    host = re.search(r"host: (.*)", run("rustc", "-vV"))[1]
    tools = Path(run("rustc", "--print", "sysroot").strip()) / "lib/rustlib" / host / "bin"
    fixtures = {(hz, 64) for hz in (10**6, 19200000, 24000000, 62500000, 10**9, 123456789)}
    for arch, platform in (("x86", "pc"), ("arm64", "qemu_virt")):
        arm = arch == "arm64"
        sizes = {}
        for bench in (False, True):
            directory = ROOT / (platform if bench else platform+"-normal")
            build = run("make", f"ARCH={arch}", f"PLATFORM={platform}", f"BUILD_DIR={directory}",
                        f"MODE={5 if bench else 0}", "CARGO_FLAGS=--features=clock-compare" if bench else "CARGO_FLAGS=")
            (directory / "build.log").write_text(build)
            elf = directory / "kernel.elf"
            sizes[directory.name] = elf.stat().st_size
            (directory / "asm.txt").write_text(run(tools / "llvm-objdump", "-d", "--demangle", elf))
            if not arm and not bench:
                guest(directory, arm, True)
        hz, rows = measure(guest(directory, arm), arm)
        fixtures.add((hz, 56 if arm else 64))
        report[arch] = dict(hz=hz, elf=sizes, rows=rows)
        summary += [f"## {arch}: {hz} Hz, ELF bytes {sizes}", "",
                    "job|path|n|median|p95|min|max|outliers|IRQ batches|fixes|reads|setups|conversions",
                    "|".join(["---"]*13)]
        for row in rows:
            summary.append("|".join(f"{v:.2f}" if isinstance(v, float) else str(v) for v in row.values()))
        summary.append("")
    binary = ROOT / "oracle"
    run("rustc", "--edition=2024", "--cfg", 'feature="clock-compare"', "--cfg", "test",
        "-C", "opt-level=s", "-C", "overflow-checks=yes", "tests/clock_oracle.rs", "-o", binary)
    summary += ["## Python integer oracle", "", "Seed, cases, pre-correction error and 24h drift:", ""]
    report["oracle"] = []
    for hz, bits in sorted(fixtures):
        record([binary, hz, bits, oracle.SEED, oracle.N//hz if oracle.N % hz == 0 else 0])
        result = oracle.verify(binary, hz, bits)
        report["oracle"].append(result)
        summary.append(f"- {result}")
    (ROOT / "results.json").write_text(json.dumps(report, indent=2)+"\n")
    (ROOT / "summary.md").write_text("\n".join(summary)+"\n")
    print("PASS", ROOT / "summary.md")


if __name__ == "__main__":
    main()
