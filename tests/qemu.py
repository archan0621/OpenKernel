"""Bounded, headless regression boot. Keep the complete serial trace."""
import re
import subprocess
import sys
import time
from pathlib import Path


def baseline(trace):
    boot, _, demo = trace.partition("DEMO\n")
    if "IPC 1024 OK" not in boot:
        return "multi-producer stress"
    if "FIFO 40 OK" not in demo:
        return "two complete bursts"
    stats = re.search(r"STATS ticks=(\d+) switches=(\d+) wakes=(\d+) idles=(\d+) sender=(\d+) receiver=(\d+)", demo)
    if not stats or min(map(int, stats.groups())) <= 0:
        return "timer, switch, wake, idle and both channel wait paths"
    demo = demo.replace(stats[0], "").replace("FIFO 40 OK", "")
    if "Task return OK" not in demo or "REAPED count=3\n" not in demo or "Preempt OK" not in demo:
        return "task return and cleanup"
    if "." not in demo.rsplit("Preempt OK", 1)[1]:
        return "heartbeat after idle"
    demo = demo.replace("Task return OK", "").replace("REAPED count=3", "").replace("Preempt OK", "")
    for marker in ("Solo yield OK", "Reclaim 32 OK before=0 after=0", "Immediate handoff OK", "Boot map OK", "Page balance OK", "Allocated 3 pages", "Freed 3 pages", "Physical address lookup successful",
                   "Successfully unmapped page", "Box release OK", "Allocated 8192 bytes", "Heap reuse OK",
                   "Double free correctly detected", "Queue OK"):
        if marker not in boot:
            return marker
    for event, count in {"E": 1, "F": 1, "S": 20, "a": 2, "b": 2, ".": 2}.items():
        if demo.count(event) < count:
            return f"{count} occurrences of {event}"


def check_errors(trace, mode):
    allowed = {
        "panic": "PANIC", "arm-panic": "PANIC",
        "fault": "EXCEPTION", "page": "EXCEPTION",
        "arm-fault": "FAULT", "arm-page": "FAULT",
    }.get(mode)
    errors = re.findall(r"PANIC|EXCEPTION|FAULT|!", trace.upper())
    if errors and errors != [allowed]:
        raise ValueError(f"unexpected kernel output: {errors}")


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
            deadline = time.monotonic() + 20
            while True:
                trace = log.read_text(errors="replace")
                check_errors(trace, mode)
                missing = baseline(trace)
                if arm:
                    marker = "ARM64 entry OK\nEL1 OK\n"
                    if mode == "arm-panic":
                        marker += "PANIC Rust halt\n"
                    missing = None if marker in trace else marker
                    if mode == "arm-fault":
                        missing = None if re.search(r"FAULT ESR=0xf200002a ELR=0x4008[0-9a-f]+ FAR=", trace) else "BRK"
                    if mode == "arm-page":
                        missing = None if re.search(r"FAULT ESR=0x96[0-9a-f]+ ELR=0x[0-9a-f]+ FAR=0x60000000", trace) else "data abort"
                    if mode == "arm":
                        missing = missing or baseline(trace)
                        for check in ("Page balance OK free=", "MMU OK", "Successfully unmapped page",
                                      "Box release OK", "Heap reuse OK", "Timer idle OK"):
                            if check not in trace:
                                missing = check
                                break
                elif mode == "page":
                    missing = None if "Successfully unmapped page\nEXCEPTION vector=14 ip=" in trace else "page fault"
                elif mode == "fault":
                    missing = None if re.search(r"EXCEPTION vector=6 ip=0x00[1-9a-f][0-9a-f]{5} error=0x0\n", trace) else "invalid opcode"
                elif mode == "panic":
                    missing = None if "Boot map OK\nPANIC Rust halt\n" in trace else "Rust panic"
                if vm.poll() is not None or time.monotonic() >= deadline:
                    raise SystemExit(f"exit or timeout waiting for {missing}: {log}")
                if not missing:
                    vm.kill()
                    vm.wait(timeout=2)
                    trace = log.read_text(errors="replace")
                    check_errors(trace, mode)
                    if mode in ("normal", "arm"):
                        broken = trace.replace("Queue OK", "")
                        if baseline(broken) != "Queue OK":
                            raise SystemExit("missing checkpoint was not detected")
                        print(next(line for line in trace.splitlines() if line.startswith("STATS")))
                    print(f"PASS {log}")
                    return trace
                time.sleep(0.05)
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
