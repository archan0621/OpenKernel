# One-shot selection protocol (frozen before trials)

Control 1e11820: unmodified periodic demo and faults, separate from selection.
Rust nightly-2025-11-15 b6d7ff3aa opt-level=s checked release, QEMU 11 TCG,
one CPU, pc qemu32 HPET 100 MHz/PIT, virt GICv2 cortex-a53 62.5 MHz,
128 MiB; also smoke virt 64 MiB. Clock B remains fixed.

Compare A remaining countdown, B absolute ns and C counter (adapted on
PC), each with D0 unconditional, D1 changed-only and D2 bounded transaction.
Hypotheses: D2 may amortize writes in bursts but not single operations;
CVAL may avoid conversion while PIT still needs translation. No prior ranking.

Require zero incorrect deliveries, missed commits, hangs or regression
failures; 100000 seeded mutations per device and cell plus boundary fixtures.
Two isolated builds, ten independent guest blocks per target each; shuffled
nine cells plus duplicate B1, warmup, seed 73100 + campaign*100 + block.
Each block/cell: >=100 short expiries, 10000 operations per ordered direction
and mixed trace, bursts of 1/2/8/32; both relative and absolute inputs.
Use active guest time including commit, excluding wait and output. Average
ns/op subcases within single, ordered, mixed, burst and phase-locked 100 Hz;
geometric mean of five B1-relative ratios. Instrumented runs diagnose
accesses; lean runs determine cost. No baseline subtraction.

Use median paired percent reduction, 10000 paired bootstrap resamples
(seed 73100), 95% percentile interval. Nominate cheapest qualifying cell
from campaign 1 only. Require >=5%, above median absolute duplicate noise,
positive lower bound and >=8 wins in each campaign. Reject repeatable
p99 dispatch latency or longest IRQ-off increases above 5% beyond duplicate
noise and resolution (one nominal count, or observed read cost if larger),
unexplained IRQs, drift or wakeups. Inspect worst cases and single-only
ranking. Within noise prefer simpler immediate commits then smaller code.
Confirm separately before enabling. Otherwise use verified B1. Keep periodic
fallback if scheduler compatibility fails. Never infer physical power.

Selection record before confirmation: PC A2 and B2 differ by 1.20 points
within 1.95% reference noise. Equal commit model. Standalone .text+.rodata
58082 vs 58050 bytes, so nominate B2.
virt A2 and B2 differ by 0.04 points within 3.86% noise. Identical
53462-byte text+rodata totals: nominate B2 by the higher point estimate.
C2's lower confidence bound was negative.
