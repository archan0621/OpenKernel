# One-shot timers

Default: PC B+D1, virt B+D2. Both store absolute boot ns and program
remaining time. There is only one compatibility timer, so the D2 matrix
gain does not predict a corresponding speedup for the scheduler.

## Paired reduction versus B+D1 (%)

| Cell | PC selection | PC confirmation | virt selection | virt confirmation |
| --- | ---: | ---: | ---: | ---: |
| A0 | -19.84 | -22.40 | -32.59 | -27.36 |
| A1 | 0.12 | -2.74 | -2.41 | 2.16 |
| A2 | 7.49 | 2.32 | 12.41 | 16.35 |
| B0 | -17.35 | -22.68 | -32.36 | -30.78 |
| B1 | 0 | 0 | 0 | 0 |
| B2 | 6.29 | 3.40 | 12.45 | 17.13 |
| C0 | -28.03 | -27.66 | -31.56 | -27.35 |
| C1 | -2.77 | -8.64 | -3.49 | 0.98 |
| C2 | -9.79 | -11.63 | 10.91 | 13.31 |

PC B2: 9 then 8 wins, intervals [4.95,9.12] and [0.67,6.64],
noise 1.95/3.36%. Confirmation misses 5%. virt B2: 8 then 9 wins,
[1.24,16.23] and [14.02,25.34], noise 3.86/2.15%. Single alone
regressed on virt in selection (20.70 vs 18.44 us), improved in
confirmation (14.58 vs 18.68 us). B2 early/late order halves were
positive in all four runs. Worst virt B2 transaction 8.453 ms in
selection vs 0.159 ms in confirmation; not reproduced, cause unknown.
PC B2 worst short lateness 1.817 ms in confirmation vs B1 1.010 ms.
The selection run of virt C2 included zero in its interval. No inference
of physical savings or real-time bounds.

The scheduler still consumes 100 Hz phase events. This is not tickless idle.
Clock B remains the monotonic source. See TIMER-PROTOCOL.md for frozen
rules; CLOCK.md uses unrelated labels for conversion policies.

## Ownership and lifetime

One boot CPU owns one timer. Hold local IRQs masked for the entire batch
or handler; no callback may suspend, reenter, enable IRQs or retain borrows.
The batch closure commits on return (including Result::Err); a nested helper
borrows the same batch. Up to 32 mutations share one commit. An error
leaves the addressed slot unchanged, not a rollback of earlier mutations.
Slots identify owners, and event IDs order equal ns deadlines. None cancels.
Replacement and cancellation linearize at slot update, before the commit
sample; a due but unclaimed alarm can still be cancelled. Once removed for
dispatch it cannot. The single production slot is not a deadline queue.
The comparison harness uses eight slots.

At is ns since the clock epoch; After starts at the sampled integer ns.
Sub-count phase cannot be observed. No delivery before the logical target:
device rounding is upward, but early signals, checkpoints and obsolete IRQs
are hints. On each IRQ invalidate the previous programming, reread the
source and drain at most the occupied slots in (deadline,id) order. Compare
C by ceil(deadline*frequency/1e9) inside the epoch horizon. For A retain
the original start and subtract elapsed time, for B retain absolute ns.
Time before the initial sample or after the documented horizon is unsupported.
Do not reuse a timer across epochs. No allocation, spinning or retry loop
in the production handler.

D0 writes on effective mutations, D1 omits unchanged live targets,
D2 delays reconciliation to scope exit, never across a switch or idle.
The checkpoint is the estimated count at programming (not a readback).
CVAL uses the full physical sample plus remaining distance, not the masked
epoch count. The supported virt guest does not cross a full physical
counter wrap. All ARM strategies cap intermediate steps at signed TVAL max.
Rearm or disable before GIC EOI, with ISB. The initial five-event EL1
self-test still uses the old TVAL control. PC mode 0 takes low then high
bytes (65536 encoded as zero); command 0x30 stops the prior countdown
pending reload. IRQ0 is the only unmasked PIC input. A pending edge may
survive reprogramming. Acknowledge after revalidation. C on PC adapts
HPET ticks to PIT ticks, not an HPET comparator. Missing HPET leaves the
original PIT mode 3 active and no hardware clock domain.

## Scheduler

The first target is now + 10 ms. Advance from that target, not the handler
timestamp. A late IRQ advances the tick count by floor(lateness/10 ms)+1,
with one sleep scan and at most one switch. Charge the whole interval to
the running task, rotate once on exhausted quantum; do not charge a task
that did not run. More than 2^31-1 missed ticks exceeds the modular sleep
contract. If committing the next phase itself crosses expiry, preserve that
phase and request a short hardware retry. Voluntary switches, test IRQs,
early signals and intermediate checkpoints do not charge scheduler time.
Existing STI/HLT and masked WFI idle protocols are unchanged.

## Reproduction

Run make clean, make ARCH=x86 PLATFORM=pc test and
make ARCH=arm64 PLATFORM=qemu_virt test. Run make timer-verify for the
host model and real smoke boots, make timer-compare for two isolated
campaigns and make timer-report for offline regeneration. Use
python3 -B tests/timer_repeat.py after both regression builds to repeat
mode 1 ten times per memory configuration. Run make clock-compare and
make clock-compare-bd separately. CI has no speed gate.

timer-results/latest points to the paired campaign directory. Each block
has a serial trace, build commands, image hash, host seconds and guest raw
counts. Each TRACE has cell, family, batch size, relative flag, operations,
active counts, largest transaction, reads, programming calls, register writes
and IRQs. Each LIVE has cell, periodic flag, requests, setup counts, handler
counts, largest setup, IRQs, non-delivering IRQs, reads, programs and writes.
L records target, entry and dispatch ns. Only diagnostic boots count device
accesses; excludes outer timing probes and console. The counters include
replay cleanup; timed replay excludes cleanup. Phase drift is last minus
first lateness. Separate 1000-period host demonstration uses identical
50 us handler delays. It is not a guest timing measurement.

Limitations: emulated single CPU, no native instruction, cycle or power
measurements. Serial output, pending IRQ windows and TCG scheduling can
affect timings. Off maxima cover timed transactions, not whole boot-time
masked regions or exception entry/exit. The delayed smoke intentionally
holds IRQs for 32 ms. The probe injects a 0.5 ms range to test chaining.
Backend timing isolates repeated relative register programming. Benchmark
stack includes a 40000-byte replay trace on the 64 KiB boot stack only.
No scheduler, channel or IPC code executes inside the isolated matrix.

## Release audit

Mode 1 ELF sections in bytes, control -> selected:

| Target | .text | .rodata | .bss |
| --- | ---: | ---: | ---: |
| PC | 35997 -> 40981 | 16524 -> 17228 | 49152 -> 48160 |
| virt | 40228 -> 40852 | 11458 -> 12010 | 95472 -> 95488 |

These are linked sections, including alignment, not live allocation.
The i386 batch reserves 256 bytes in its prologue and the wide
ceil helper reserves 176; no high-water measurement. The final virt ELF
has TVAL but no CVAL write. Both retain the 10-tick quantum. Control
and selected FIFO 40 regression samples showed 266 ticks, 90 switches,
54 wakes and 23 idle transitions. These are not IRQ savings.

Scope limits: the fake clock checks exact logical events, not a cycle-level
PIC/GIC model. No claim of exhaustive pending-edge behavior. Expiry tests
use narrowed checkpoints, not a full signed TVAL wait. Diagnostic reads
count the device interface, not each MMIO component of a split sample.
Skipped writes are observable as differences in programming calls, not
individual classified reasons. The benchmark does not measure an entire
scheduler workload for every cell or a standalone per-cell speedup.
