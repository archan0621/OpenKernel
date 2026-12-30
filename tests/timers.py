"""Bounded real-device boots. All raw data lives outside make clean."""
import hashlib
import json
import os
from pathlib import Path
import shlex
import subprocess
import sys
import time

from qemu import check_errors

ROOT = Path("timer-results")
ARCH = ["x86", "arm64"]


def parse(trace, seed):
    check_errors(trace, "normal")
    lines = iter(trace.splitlines())
    header = next(x for x in lines if x.startswith("SHOT "))
    mode, hz, cost = map(int, header.split()[1:])
    assert mode == seed and hz > 0 and cost > 0
    backend = int(next(lines).split()[1])
    cells = []
    for _ in range(10):
        tag, cell, retry, irqs = next(lines).split()
        assert tag == "CHECK" and int(irqs) > 0
        replay, live = [], []
        for relative in range(2):
            for kind, k in [(0,1),(1,1),(2,1),(3,1),(3,2),(3,8),(3,32)]:
                fields = next(lines).split()
                assert fields[:2] == ["TRACE", cell]
                a,b,c,n,total,off,reads,programs,writes,irq = map(int, fields[2:])
                assert (a,b,c) == (kind,k,relative) and n == (64 if seed == 7 else 10000)
                replay.append(dict(kind=a, batch=b, relative=c, n=n, time=total, off=off,
                                   reads=reads, programs=programs, writes=writes, irq=irq))
        for periodic in range(2):
            fields = next(lines).split()
            assert fields[:3] == ["LIVE", cell, str(periodic)]
            n,total,handler,off,irq,early,reads,programs,writes = map(int, fields[3:])
            assert n == ((4,2) if seed == 7 else (100,10))[periodic]
            samples = []
            for i in range(n):
                fields = next(lines).split()
                assert fields[0] == "L"
                target,entry,dispatch = map(int, fields[1:])
                assert dispatch >= target and dispatch >= entry
                if periodic and i:
                    assert target == samples[0][0]+i*10000000
                samples.append([target,entry,dispatch])
            live.append(dict(n=n,time=total,handler=handler,off=off,irq=irq,early=early,
                             reads=reads,programs=programs,writes=writes,samples=samples))
        assert next(lines) == f"CELL {cell} OK"
        cells.append(dict(cell=int(cell), checkpoints=int(retry), sparse=int(irqs), replay=replay, live=live))
    assert sorted(c["cell"] for c in cells) == sorted([*range(9),4])
    assert list(lines) == ["SHOT DONE"]
    return dict(seed=seed, hz=hz, read256=cost, backend128=backend, cells=cells)


def run(folder, cmd, **kwargs):
    with (folder / "commands.txt").open("a") as log:
        print(shlex.join(map(str,cmd)), file=log)
    return subprocess.run(cmd, **kwargs)


def boot(folder, arch, seed, stats, ram=128):
    arm = arch == "arm64"
    out = folder / f"{arch}-{seed}-{'stats' if stats else 'lean'}"
    out.mkdir(exist_ok=True)
    env = dict(os.environ, CARGO_TARGET_DIR=str(folder.absolute()/"cargo"))
    with (out/"make.txt").open("w") as f:
        run(folder, ["make", f"BUILD_DIR={out}", f"MODE={seed}", f"ARCH={arch}",
                     "PLATFORM="+("qemu_virt" if arm else "pc"),
                     "CARGO_FLAGS=--features="+("timer-stats" if stats else "timer-test")],
            stdout=f, stderr=subprocess.STDOUT, check=True, env=env, timeout=180)
    log = out / f"{ram}.log"
    cmd = (["qemu-system-aarch64","-machine","virt,gic-version=2","-cpu","cortex-a53","-kernel",out/"kernel.bin"]
           if arm else ["qemu-system-i386","-machine","pc","-cdrom",out/"archanOS.iso"])
    cmd += ["-m",f"{ram}M","-smp","1","-accel","tcg","-display","none","-no-reboot","-monitor","none","-serial","stdio"]
    start = time.monotonic()
    with log.open("wb") as f:
        try:
            # The test kernel halts after the sentinel; enforce an independent host timeout.
            with (folder/"commands.txt").open("a") as commands:
                print(shlex.join(map(str,cmd)), file=commands)
            with subprocess.Popen(cmd, stdout=f) as vm:
                try:
                    while True:
                        trace = log.read_text()
                        check_errors(trace,"normal")
                        if "SHOT DONE\n" in trace:
                            break
                        if vm.poll() is not None or time.monotonic()-start > 120:
                            raise RuntimeError(str(log))
                        time.sleep(.1)
                finally:
                    vm.kill()
        except Exception:
            print("Failed:",log)
            raise
    data = parse(log.read_text(), seed)
    data.update(host_seconds=time.monotonic()-start, sha256=hashlib.sha256((out/"kernel.elf").read_bytes()).hexdigest())
    log.with_suffix(".json").write_text(json.dumps(data))
    print(out,ram,round(data["host_seconds"],2),flush=True)


def verify(arches):
    folder=ROOT/"verify"
    folder.mkdir(parents=True,exist_ok=True)
    exe=folder/"model"
    run(folder,["rustc","--edition=2024","--cfg","test","-O","-C","overflow-checks=yes","tests/timer_model.rs","-o",exe],check=True)
    run(folder,[exe],check=True,timeout=40)
    for arch in arches:
        boot(folder,arch,7,True)
        if arch=="arm64":
            boot(folder,arch,7,True,64)


def campaigns():
    import tempfile
    base=Path(tempfile.mkdtemp(prefix="pair-",dir=str(ROOT))).resolve().relative_to(Path.cwd().resolve())
    (ROOT/"latest").write_text(str(base))
    for campaign in range(2):
        folder=base/str(campaign)
        folder.mkdir()
        (folder/"revision").write_bytes(subprocess.check_output(["git","rev-parse","HEAD"]))
        for arch in ARCH:
            for i in range(10):
                boot(folder,arch,73100+100*campaign+i,False)
            boot(folder,arch,73100+100*campaign,True)


if __name__=="__main__":
    ROOT.mkdir(exist_ok=True)
    if sys.argv[1]=="verify":
        verify(sys.argv[2:] or ARCH)
    else:
        if sys.argv[1]=="compare":
            verify(ARCH)
            campaigns()
        from timer_report import report
        report(ROOT)
