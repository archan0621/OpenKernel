use crate::{platform, time};
use core::sync::atomic::{AtomicBool, Ordering};
static RUNNING: AtomicBool = AtomicBool::new(false);

pub fn switch() {
    // SAFETY: EL1h SVC 0 returns through the same frame as a timer IRQ.
    unsafe { asm!("svc #0") }
}

#[unsafe(no_mangle)]
extern "C" fn arm_switch(frame: usize) -> usize {
    crate::scheduler::schedule(frame, None)
}

pub fn start() {
    RUNNING.store(true, Ordering::Release);
    arm_timer();
}

pub unsafe fn initial(top: *mut u8, start: extern "C" fn()) -> usize {
    assert_eq!(top.addr() % 16, 0);
    // SAFETY: caller grants an aligned private stack. ERET restores EL1h,
    // IRQ unmasked, with SP pointing immediately above this frame.
    unsafe {
        let frame = top.cast::<Frame>().sub(1);
        frame.write(Frame {
            regs: [0; 31],
            pc: start as usize as u64,
            status: 0x345,
            pad: 0,
        });
        frame.addr()
    }
}
use core::{
    arch::{asm, global_asm},
    fmt::Write,
    mem::{offset_of, size_of},
};

#[repr(C, align(16))]
struct Frame {
    regs: [u64; 31],
    pc: u64,
    status: u64,
    pad: u64,
}
const _: () = assert!(
    size_of::<Frame>() == 272 && offset_of!(Frame, pc) == 248 && offset_of!(Frame, status) == 256
);
global_asm!(include_str!("vectors.S"),size=const size_of::<Frame>(),pc=const offset_of!(Frame,pc));

pub fn install() {
    unsafe extern "C" {
        static vectors: u8;
    }
    // SAFETY: permanent 2 KiB aligned vector table, executing at EL1h.
    unsafe {
        asm!("msr vbar_el1, {}","isb",in(reg)&raw const vectors);
    }
}

struct Emergency;
impl Write for Emergency {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        for byte in s.bytes() {
            platform::serial(byte);
        }
        Ok(())
    }
}
#[unsafe(no_mangle)]
extern "C" fn arm_fault(esr: u64, elr: u64, far: u64) -> ! {
    let _ = writeln!(Emergency, "FAULT ESR={esr:#x} ELR={elr:#x} FAR={far:#x}");
    loop {
        platform::halt();
    }
}

const DIST: usize = 0x08000000;
const CPU: usize = 0x08010000;
fn put(addr: usize, value: u32) {
    // SAFETY: addresses below are aligned GICv2 registers in device mappings.
    unsafe {
        (addr as *mut u32).write_volatile(value);
    }
}
fn arm_timer() {
    // SAFETY: QEMU exposes EL1 physical timer PPI 30. Rearm before EOI.
    unsafe {
        asm!("mrs x9,cntfrq_el0","mov x10,#100","udiv x9,x9,x10",
        "msr cntp_tval_el0,x9","mov x9,#1","msr cntp_ctl_el0,x9","isb",out("x9")_,out("x10")_);
    }
}
#[unsafe(no_mangle)]
extern "C" fn arm_irq(frame: usize) -> usize {
    // SAFETY: one IAR read acknowledges one IRQ on this core.
    let ack = unsafe { ((CPU + 12) as *const u32).read_volatile() };
    if ack & 1023 == 1023 {
        return frame;
    }
    assert_eq!(ack & 1023, 30);
    arm_timer();
    put(CPU + 16, ack);
    let ticks = time::tick();
    assert_eq!(frame % 16, 0);
    if RUNNING.load(Ordering::Acquire) {
        crate::scheduler::schedule(frame, Some(ticks as u32))
    } else {
        frame
    }
}

pub fn timer_test() {
    put(DIST + 0x41c, 0x80808080);
    put(DIST + 0x100, 1 << 30);
    put(CPU + 4, 0xff);
    put(CPU, 1);
    put(DIST, 1);
    let start: u64;
    let end: u64;
    let freq: u64;
    // SAFETY: EL1 counter is readable; IRQs remain masked until WFI.
    unsafe {
        asm!("mrs {},cntpct_el0","mrs {},cntfrq_el0",out(reg)start,out(reg)freq);
    }
    arm_timer();
    while time::elapsed() < 50 {
        // SAFETY: WFI observes a pending masked IRQ. Open delivery only
        // after wake, then mask again before inspecting the clock.
        unsafe {
            asm!("wfi", "msr daifclr,#2", "isb", "msr daifset,#2");
        }
    }
    // SAFETY: mask the timer until the workload is ready.
    unsafe {
        asm!("msr cntp_ctl_el0,xzr","isb","mrs {},cntpct_el0",out(reg)end);
    }
    assert!(end - start >= freq / 25 && time::elapsed() == 50);
    crate::console::write("Timer idle OK\n");
}
