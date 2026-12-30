# Open Kernel

OpenKernel is a freestanding Rust kernel experiment for single-core QEMU.

| Target | Boot and console | Regression coverage |
| --- | --- | --- |
| i386 PC | GRUB Multiboot2, VGA, COM1 | Memory, faults, scheduler, IPC |
| AArch64 virt | Raw image, PL011 | Same suite, plus DTB at 64 and 128 MiB |
| Physical devices, SMP, userspace, tickless policy | Not supported | Not tested |

## Reproduce

Install rustup first. The pinned nightly-2025-11-15 installs rust-src,
rustfmt, LLVM tools and the AArch64 soft-float target. The first build
needs network access. Linux (Ubuntu 24.04, x86-64):

```sh
sudo apt-get update
sudo apt-get install make python3 build-essential nasm binutils grub-common grub-pc-bin xorriso mtools qemu-system-x86 qemu-system-arm
```

macOS (Apple Silicon, Xcode command line tools and Homebrew):

```sh
brew install nasm x86_64-elf-binutils i686-elf-grub xorriso mtools qemu python
```

Local versions: QEMU 11.0.0, NASM 3.01, binutils 2.46, GRUB 2.12,
xorriso 1.5.8. Use GNU Make:

```sh
make ARCH=x86 PLATFORM=pc
make ARCH=x86 PLATFORM=pc test
make ARCH=x86 PLATFORM=pc run
make ARCH=arm64 PLATFORM=qemu_virt
make ARCH=arm64 PLATFORM=qemu_virt test
make ARCH=arm64 PLATFORM=qemu_virt run
```

Each test runs host fixtures and separate normal, panic, synchronous
exception and unmapped-read boots. The normal test requires two bursts
of 20 ordered messages, a 16-slot queue, both wait paths, preemption
and progress after idle. It also checks a deliberately removed marker.
Serial logs under `build/**/*.log` are collected by CI even on failure.
Before the demo, the regression boot checks 64 solo yields under nested
IRQ masks, 256 request/reply exchanges, 32 short tasks under continuous
CPU load and 1,024 transfers between two producers and two consumers.
The latter records messages by dequeue position, not console order.
STATS excludes these probes and samples timer events, switches, wakeups, transitions to idle and
channel wakes at dequeue 40; exact interleaving is not a contract.
The 100 Hz tick preserves the ten-tick quantum. A phase-locked
[one-shot timer](TIMER.md) provides it on PC with HPET and on virt.
Idle is still periodic. Run `make timer-help` for verification commands.
Heap capacity is 256 KiB
and 256 live spans. Yield, sleep, channel waits and exit switch via
INT 48 or SVC 0 without acknowledging a timer or charging a tick.
Only the idle task waits for an interrupt when no work is ready.
There is no SMP synchronization.

## Task lifetime

Only the selected task runs. Idle is static and never linked. A task
can own one set of intrusive links: ready, sleeping, channel waiter or
retired. The channel registers the waiter and blocks it under one IRQ
mask. Its mutable borrow ends before the trap. A wake detaches a waiter
before enqueuing it as ready. No shared scheduler borrow spans a switch.

Exit retires the current task but cannot release its active 16 KiB stack.
At the next scheduler entry, the previous return from interrupt has
completed on another stack. Reclaim at most one earlier retiree before
selecting the next task. Each entry can retire at most one, so a backlog
cannot grow. Idle also performs this step when it resumes. This avoids
an extra worker or timer. Reclamation includes two checked frees, each
bounded by the fixed 256-entry heap. No serial output occurs in the reaper.

The i386 path restores IF via IRET; EL1 restores DAIF via SPSR and ERET.
Local mask restoration is per suspended stack. Timer IRQs alone advance
the scheduler tick. The diagnostic IRQ control counts events in 10 ms
units, not elapsed time. See [monotonic time](CLOCK.md) for the independent
hardware clock and `make clock-compare` experiment. Zero ticks yields; positive
sleeps are limited to 2,147,483,647 ticks for signed modular comparisons.
The sleep queue is still scanned on each tick.

## QEMU virt

Use `make ARCH=arm64 PLATFORM=qemu_virt`, append `run` or `test`.
The default `make`, `make run` and `make test` select x86 PC.
Use QEMU system emulation, one Cortex-A53, GICv2, 128 MiB, no firmware.
QEMU loads the raw image at 0x40080000 in EL1 with the DTB in x0.
Entry masks exceptions, clears BSS, sets a 16-byte aligned 64 KiB
stack and passes x0, the link-time mode and CurrentEL to Rust.
The early serial driver uses the virt PL011 at 0x09000000.

EL1 uses TTBR0 with a 39-bit VA and 4 KiB granule. Permanent tables
identity map the DTB RAM bank with 2 MiB normal blocks. Device blocks
at 0x08000000 and 0x09000000 are execute-never. The scratch window at
0x60000000 uses individual pages and explicit TLB invalidation.

GICv2 delivers physical timer PPI 30. The first five events validate
idle wake before scheduling begins. IRQ entry saves x0-x30, ELR and
SPSR on the interrupted stack; the scheduler returns a 16-byte aligned
frame to restore via ERET. The soft-float target forbids FP/SIMD use;
those registers are not saved. No tasks may use them in inline assembly.

## Migration baseline

The i386 directory is permanent. Its 4 KiB child tables are owned by
the directory and released on last unmap. Leaf frames remain caller
owned. Page zero is absent; the rest of the low 128 MiB is identity
mapped. Only the boot CPU edits mappings before enabling interrupts.

The Rust boot record owns up to 128 copied physical ranges (reserved
ranges take precedence), including low memory through the kernel end,
the 64 KiB boot stack below 9 MiB and the GRUB buffer. Only the boot
CPU writes it. No C objects are linked. The original 128 glyphs are
stored as Rust data. The heap now counts 8,264 payload bytes for the
same requests, excluding padding. The PMM counts only eligible frames;
page zero is deliberately absent instead of a failed identity map.

Unsafe boundaries: NASM enters with DF clear, IRQs masked and ESP
aligned before calls. Interrupt stubs save segment and general registers
and normalize error codes into a 68-byte ring-zero frame. Rust returns
a live frame pointer for IRET. The single CPU masks IRQs while accessing queues,
allocator metadata and console state. Page table and device writes use
volatile pointers. No SIMD context or userspace is supported.

Install rustup and run `make`. The pinned nightly enables Cargo
`-Zbuild-std=core,alloc` with compiler memory routines for the custom i386
soft-float target. No libc or unwinder is linked. The entry stub aligns
ESP to 16 before cdecl calls. The test also boots a panic probe.

Run `make clean` then `make test` with Python 3 and QEMU. The host stops
the test VM on success, failure or a 20-second deadline. Inspect
`build/test/archanOS.log` for the serial trace. Interactive `make run`
uses a separate build.

At 0d42ad3 (128 MiB PC), the ELF was 48,080 bytes. LOAD memory sizes
were 0x6671, 0x1c80 and 0x20950. The instrumented C kernel reported
64,876 free pages out of 32,480 (incorrect), dropping by three and
recovering after free. One identity mapping failed. The high mapping,
heap reuse, duplicate-free rejection and return from 8,272 used bytes
to zero worked. These checks measure behavior, not energy.

방화벽을 만들던 보안 회사 재직 시절 자체 OS를 개발하며 어깨 넘어로 배운것들에 기반하여 운영체제 deepdive 학습을 목적으로 만들고 있습니다.   

POSIX 표준을 철저하게 준수하여 개발 할 예정입니다.

## Build

`Makefile`이 커널 빌드의 기준입니다.

```bash
make
```

빌드가 성공하면 ISO 이미지가 생성됩니다.

```text
build/archanOS.iso
```

전체를 깨끗하게 다시 빌드하려면 다음 명령을 사용합니다.

```bash
make rebuild
```

기존 `build.sh`도 같은 경로를 사용합니다.

```bash
./build.sh
```

## Run

QEMU로 실행하려면 다음 중 하나를 사용합니다.

```bash
make run
```

```bash
./run_qemu.sh
```

`run_qemu.sh`는 ISO가 없으면 먼저 `make`로 빌드한 뒤 QEMU를 실행합니다.

See the reproduction steps above for host dependencies.
