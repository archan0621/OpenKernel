"""Repeat the already built mode-1 images and preserve all serial traces."""
import shutil
import sys
from pathlib import Path
from qemu import run

out = Path("timer-results/final-boots")
out.mkdir(parents=True, exist_ok=True)
for arch, image, mode, ram in [
    ("x86", "build/test/archanOS.iso", "normal", 128),
    ("arm64", "build/arm64/test/kernel.bin", "arm", 128),
    ("arm64", "build/arm64/test/kernel.bin", "arm", 64),
]:
    if sys.argv[1:] and arch not in sys.argv[1:]:
        continue
    image = Path(image)
    for i in range(10):
        try:
            run(image, mode, ram)
        finally:
            log = image.with_suffix(".small.log" if ram == 64 else ".log")
            shutil.copy(log, out / f"{arch}-{ram}-{i}.log")
