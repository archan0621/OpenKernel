"""Bounded, headless regression boot. Keep the complete serial trace."""
import re
import subprocess
import sys
import time
from pathlib import Path


CHECKS = (
    "Boot map OK", "Allocated 3 pages", "Freed 3 pages", "Page balance OK",
    "Physical address lookup successful", "Successfully unmapped page",
    "Box release OK", "Allocated 8192 bytes", "Heap reuse OK",
    "Double free correctly detected", "Solo yield OK", "Queue OK",
)
PROBES = {
    "panic": r"Boot map OK\nPANIC Rust halt",
    "arm-panic": r"EL1 OK\nPANIC Rust halt",
    "fault": r"EXCEPTION vector=6 ip=0x00[1-9a-f][0-9a-f]{5} error=0x0",
    "page": r"Successfully unmapped page\nEXCEPTION vector=14 ip=0x00[1-9a-f][0-9a-f]{5} error=0x0",
    "arm-fault": r"FAULT ESR=0xf200002a ELR=0x[0-9a-f]+ FAR=0x[0-9a-f]+",
    "arm-page": r"Successfully unmapped page\nFAULT ESR=0x96000007 ELR=0x[0-9a-f]+ FAR=0x60000000",
}


def clock_record(trace, arm):
    records = [line for line in trace.splitlines() if line.startswith("CLOCK")]
    if len(records) != 1:
        return None
    match = re.fullmatch(
        r"CLOCK source=(hpet|cntpct) hz=(\d+) bits=(\d+) origin=(\d+) max_ns=(\d+) masked_ns=(\d+) irq_delta=0",
        records[0])
    if not match or match[1] != ("cntpct" if arm else "hpet"):
        return None
    hz, bits, origin, limit, progress = map(int, match.groups()[1:])
    if not 100 <= hz < 2**32 or bits != (56 if arm else 64) or origin >= 2**bits:
        return None
    counts = min(2**(bits-1)-1, (2**64-1)*hz//10**9)
    if limit != counts*10**9//hz or not 0 < progress <= limit:
        return None
    return hz


def baseline(trace, arm=False):
    boot, _, demo = trace.partition("DEMO\n")
    if not clock_record(boot, arm):
        return "clock configuration"
    progress = re.search(r"(?m)^PROGRESS ns=([1-9]\d*) irqs=([1-9]\d*) control_ms=(\d+)$", boot)
    if not progress or int(progress[2])*10 != int(progress[3]):
        return "IRQ progress"
    for pattern in (r"Immediate handoff OK switches=[1-9]\d* elapsed_ns=[1-9]\d*",
                    r"Reclaim 32 OK before=0 after=0",
                    r"IPC 1024 OK sender=[1-9]\d* receiver=[1-9]\d*"):
        if not re.search("(?m)^" + pattern + "$", boot):
            return pattern
    for marker in CHECKS:
        if not re.search("(?m)^" + re.escape(marker) + r"(?: (?:free|used)=\d+)?$", boot):
            return marker
    if "FIFO 40 OK\n" not in demo:
        return "two complete bursts"
    stats = re.search(r"(?m)^STATS ticks=(\d+) switches=(\d+) wakes=(\d+) idles=(\d+) sender=(\d+) receiver=(\d+)\n", demo)
    if not stats or min(map(int, stats.groups())) <= 0:
        return "scheduler statistics"
    if "." not in demo.partition("Preempt OK")[2]:
        return "heartbeat after preemption"
    for marker in (stats[0], "REAPED count=3\n", "FIFO 40 OK\n", "Task return OK\n", "Preempt OK\n"):
        if marker not in demo:
            return marker
        demo = demo.replace(marker, "")
    for event, count in {"E": 1, "F": 1, "S": 40, "a": 2, "b": 2, ".": 2}.items():
        if demo.count(event) < count:
            return f"{count} occurrences of {event}"


def check_errors(trace, mode):
    allowed = {
        "panic": "PANIC", "arm-panic": "PANIC",
        "fault": "EXCEPTION", "page": "EXCEPTION",
        "arm-fault": "FAULT", "arm-page": "FAULT",
    }.get(mode)
    errors = re.findall(r"\b(?:PANIC|FAULT|EXCEPTION|FAIL(?:ED|URE)?)\b|PANIC(?= RUST HALT)|FAULT(?= ESR=)|EXCEPTION(?= VECTOR=)|!", trace.upper())
    if errors and errors != [allowed]:
        raise ValueError(f"unexpected kernel output: {errors}")


def validate(trace, mode):
    check_errors(trace, mode)
    arm = mode.startswith("arm")
    entry = "ARM64 entry OK\nEL1 OK\n" if arm else "Rust entry OK\n"
    if entry not in trace:
        return "kernel entry"
    if mode in PROBES:
        return None if re.search(r"(?m)^" + PROBES[mode] + r"\n\Z", trace) else mode
    if mode not in ("normal", "arm"):
        raise ValueError(f"unknown boot mode: {mode}")
    if arm and ("MMU OK\n" not in trace or "Timer idle OK\n" not in trace):
        return "MMU and timer"
    return baseline(trace, arm)


def wait_for_boot(vm, log, mode, timeout=20):
    deadline = time.monotonic() + timeout
    while True:
        trace = log.read_text(errors="replace")
        missing = validate(trace, mode)
        if vm.poll() is not None:
            raise ValueError("premature QEMU exit")
        if time.monotonic() >= deadline:
            raise ValueError(f"timeout waiting for {missing}")
        if not missing:
            vm.kill()
            vm.wait(timeout=2)
            trace = log.read_text(errors="replace")
            if validate(trace, mode):
                raise ValueError("invalid final trace")
            return trace
        time.sleep(0.05)


def run(image, mode="normal", ram=128):
    arm = mode.startswith("arm")
    assert (image.parent / "kernel.elf").read_bytes()[4] == (2 if arm else 1)
    log = image.with_suffix(".log")
    if ram != 128:
        log = image.with_suffix(".small.log")
    log.write_bytes(b"")
    command = ["qemu-system-i386", "-cdrom", str(image), "-display", "none",
               "-no-reboot", "-monitor", "none", "-serial", f"file:{log}"]
    if arm:
        command[:3] = ["qemu-system-aarch64", "-machine", "virt,gic-version=2", "-cpu", "cortex-a53",
                       "-smp", "1", "-m", f"{ram}M", "-kernel", str(image)]
    with subprocess.Popen(command) as vm:
        try:
            trace = wait_for_boot(vm, log, mode)
            if mode in ("normal", "arm"):
                print(next(line for line in trace.splitlines() if line.startswith("STATS")))
            print(f"PASS {log}")
            return trace
        except ValueError as error:
            raise SystemExit(f"{log}: {error}") from error
        finally:
            vm.kill()


if __name__ == "__main__":
    image = Path(sys.argv[1])
    normal = run(image, *sys.argv[2:])
    if sys.argv[2:] == ["arm"]:
        small = run(image, "arm", 64)
        def free(trace):
            return int(re.search(r"free=(\d+)\n", trace)[1])
        assert free(normal) - free(small) == 16384
