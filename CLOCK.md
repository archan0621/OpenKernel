# Monotonic time

`clock::now()` returns optional nanoseconds since hardware clock initialization,
including ordinary idle, not UTC. Equal readings are valid. The boot CPU
publishes an immutable epoch before interrupts. Reads need neither allocation
nor IRQ masking. Only the IRQ control and masked progress test require local
interrupt exclusion. IRQ0/PPI 30 still drive the 100 Hz tick, ten-tick quantum
and modular sleep queue. No extra interrupt sources are enabled.

* QEMU virt Cortex-A53: cache CNTFRQ_EL0, use ISB / MRS CNTPCT_EL0 / ISB
  to order the physical sample with respect to execution. Use the low
  56 bits conservatively. Observed 62.5 MHz, nominal 16 ns/count. The same
  frequency drives CNTP_TVAL_EL0. Invalid firmware frequency is fatal here:
  this platform also needs the generic timer for IRQ delivery.
* QEMU PC: map the machine's HPET page at 0xfed00000 with PCD/PWT under
  default PAT. Check capabilities, 64-bit width, integral Hz from the
  femtosecond period, enable readback and progress. Ordered volatile UC
  high/low/high loads retry a torn sample at most twice. Observed 100 MHz,
  nominal 10 ns/count. This is not general ACPI discovery. No independent
  alternate with a known frequency is supported on default qemu32; don't
  guess TSC frequency or take over PIT channel 0. Without HPET, normal PC
  boots explicitly retain only IRQ accounting; regression boots require
  hardware. The comparison also boots a PC with HPET disabled.

## Arithmetic contract

For N = 10^9 and 0 < F < 2^32, subtract the masked origin modulo 2^bits.
Reject deltas above min(2^(bits-1)-1, floor((2^64-1) F/N)). Boot lifetime
must stay within this horizon, not merely the time between reads: a whole
missed wrap cannot be detected. Limits observed: 576460752303423472 ns on
virt and 18446744073709551610 ns on PC. A reset, suspend offset or source
change would require a new epoch and cancellation or rebasing of deadlines.
There is no such transition today. Deadline checks reject different epoch
references. No raw deadline is used in scheduler policy.

A divides d N by F in u128. B uses m = floor(2^64 N/F), computed once.
d m <= (2^64-1) 2^64 fits u128; truncation before the final floor loses
less than d/2^64 ns for positive d (zero at d=0), hence less than 0.5 ns.
The integer estimate L can only be exact or one low. Compare (L+1) F
with d N in u128 to recover the exact floor without division. For B
deadline checks only D = L+1 needs an exact fallback. No segmentation.
C converts timestamps on demand via A. It checks raw counts against
ceil(D F/N) from the origin or start + ceil(delay F/N) for relative timers.
Reject durations outside the remaining horizon before adding. A and B
convert the difference from the start, never subtract two rounded times.

## Reproduction

Run the README setup, then:

```sh
make clean
make ARCH=x86 PLATFORM=pc test
make ARCH=arm64 PLATFORM=qemu_virt test
make clock-compare
```

Reference 7c6a0d2 on Darwin 27.3.0 arm64, Python 3.15.3, pinned
nightly-2025-11-15 (rustc 1.93.0-nightly b6d7ff3aa, LLVM 21.1.5),
NASM 3.01, binutils 2.46, QEMU 11.0.0 TCG, one CPU. PC i440fx qemu32
128 MiB; virt GICv2 Cortex-A53 128 MiB plus 64 MiB regression.
Release size optimization, overflow checks, abort, soft float, custom
i386 build-std core/alloc and aarch64-unknown-none-softfloat. Reference
test ELFs: 94188 / 1087888 bytes; 11 Rust, 5 Python, 9 guest boots passed.
FIFO 40: 266 ticks, 90 switches, 54 wakes, 23 idle entries on both.

See build/clock/{commands.txt,results.json,summary.md} and per-image
serial.log, asm.txt and build.log. Mode 5 and the clock-compare feature
are separate from normal boots. Python big integers check sorted random
and boundary cases including wrap. The +/-20 ppm model quantizes source
counts before conversion; about +/-1.728 s/day is source drift, not
conversion error. Synthetic runner tests are not guest measurements.

Each job warms up once then rotates A/B/C over 30 batches of 4096 results.
Timestamp replays 64 samples; setup returns a black-boxed deadline.
Poll reuses a threshold at sample 32; replay includes one setup per K
checks. Live reads twice per new one-hour delay. Shared/separate alternate
expired and future deadlines for eight consumers. IRQ deltas bracket timing
and may include edge interrupts; no serial output inside timing. Controls
are not subtracted. Times are guest virtual ns, not cycles, host timing,
Linux performance or physical power. Dynamic instruction counts unavailable.

Two initial runs gave timestamp medians around 64 vs 708 ns (B vs A, PC)
and 21 vs 31 ns (virt). Choose corrected B for now(). In optimized output
A used inline wide division on i386 and __udivti3 on ARM64; B uses
multiword multiplies or MUL/UMULH without a division call on the read path.
Revisit if native workloads erase the difference or the horizon changes.
C saves repeated conversions but pays more at setup. At 64 and 1024 checks
it consistently won replay; at eight PC results can overlap. A and C
timestamp conversion are the same algorithm. Do not infer rankings from
small differences. Deadline strategies remain experimental.
