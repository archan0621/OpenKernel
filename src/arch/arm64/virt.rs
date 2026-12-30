use crate::console::write;
use core::arch::{asm, global_asm};

global_asm!(include_str!("entry.S"));
pub const RAM_BASE: usize = 0x40000000;
pub const CLOCK_NAME: &str = "cntpct";
pub fn clock_init() -> Option<(u64, u32)> {
    let hz: u64;
    // SAFETY: EL1 physical counter frequency is supplied by virt firmware.
    unsafe {
        asm!("mrs {},cntfrq_el0",out(reg)hz);
    }
    (100..=u32::MAX as u64).contains(&hz).then_some((hz, 56))
}
pub fn counter() -> u64 {
    let value: u64;
    // SAFETY: EL1 has physical counter access. Serialize both sides of
    // the non-self-synchronizing Cortex-A53 system register read.
    unsafe {
        asm!("isb","mrs {},cntpct_el0","isb",out(reg)value);
    }
    value
}
mod fdt;
pub fn program(w: crate::shot::Write) {
    use crate::shot::Write;
    // SAFETY: sole EL1 physical timer owner; caller masks local IRQs.
    // Publish the compare value before enabling and deassert before EOI.
    unsafe {
        match w {
            Write::Off => {
                asm!("msr cntp_ctl_el0,xzr", "isb");
                return;
            }
            Write::Relative(n) => asm!("msr cntp_tval_el0,{}",in(reg)u64::from(n)),
            #[cfg(feature = "timer-test")]
            Write::Absolute(n) => asm!("msr cntp_cval_el0,{}",in(reg)n),
            #[cfg(not(feature = "timer-test"))]
            Write::Absolute(_) => unreachable!("TVAL-only production policy"),
        }
        asm!("msr cntp_ctl_el0,{}","isb",in(reg)1u64);
    }
}

pub fn serial(byte: u8) {
    let uart = 0x09000000 as *mut u32;
    // SAFETY: QEMU virt PL011 data and flag registers are identity accessible.
    unsafe {
        while uart.add(6).read_volatile() & 32 != 0 {
            core::hint::spin_loop();
        }
        uart.write_volatile(byte.into());
    }
}

pub fn irq_masked() -> bool {
    let flags: u64;
    // SAFETY: EL1 may read its local exception masks.
    unsafe { asm!("mrs {}, daif", out(reg) flags) }
    flags & 0x80 != 0
}

pub fn critical<R>(f: impl FnOnce() -> R) -> R {
    let flags: u64;
    // SAFETY: EL1, save and mask local IRQs. No shared borrow may
    // survive a software switch inside the closure.
    unsafe {
        asm!("mrs {}, daif","msr daifset, #2",out(reg)flags);
    }
    let result = f();
    // SAFETY: restore exactly the caller mask.
    unsafe {
        asm!("msr daif, {}",in(reg)flags);
    }
    result
}
pub fn halt() {
    // SAFETY: terminal path, interrupts remain masked.
    unsafe {
        asm!("msr daifset, #15", "wfi");
    }
}

pub fn cpu_idle() {
    // SAFETY: task wait point with no outstanding queue borrows. WFI
    // completes on pending IRQ even while masked; resume with IRQs enabled.
    unsafe {
        asm!("msr daifset,#2", "wfi", "msr daifclr,#2", "isb");
    }
}
#[cfg(feature = "timer-test")]
pub fn probe_window() {
    // SAFETY: boot probe owns DAIF.I, no timer borrow is live.
    unsafe { asm!("msr daifclr,#2", "isb", "msr daifset,#2") }
}
#[cfg(feature = "timer-test")]
pub fn probe_idle() {
    // SAFETY: test owner enters masked. A pending PPI wakes WFI.
    unsafe {
        asm!("wfi", "msr daifclr,#2", "isb", "msr daifset,#2");
    }
}

pub fn wait_turn(turn: &core::sync::atomic::AtomicU32, expected: u32) {
    let result: u64;
    // SAFETY: test-only acquire loads from a live atomic. Keep different
    // caller-saved register values across timer preemptions on each stack.
    unsafe {
        asm!("mov x9,{seed}","mov x10,sp","2:","ldar w11,[{ptr}]",
             "cmp w11,{seed:w}","b.ne 2b","mov {out},sp","eor {out},{out},x10",
             "eor {out},{out},x9",seed=in(reg)u64::from(expected),ptr=in(reg)turn,
             out=out(reg)result,out("x9")_,out("x10")_,out("x11")_,options(nostack));
    }
    assert_eq!(result, u64::from(expected));
}

#[unsafe(no_mangle)]
extern "C" fn arm_main(dtb: usize, mode: u32, el: u64) -> ! {
    write("ARM64 entry OK\n");
    assert_eq!(el, 4);
    write("EL1 OK\n");
    if mode == 2 {
        panic!("probe");
    }
    use core::fmt::Write;
    let _ = writeln!(crate::console::Output, "DTB {dtb:#x}");
    // SAFETY: QEMU supplies the mapped DTB in x0. Single writer before IRQs.
    unsafe {
        crate::BOOT = Some(fdt::load(dtb).expect("virt DTB"));
    }
    write("Boot map OK\n");
    crate::check_pages();
    crate::paging::vmm_init();
    crate::clock::init();
    write("MMU OK\n");
    crate::traps::install();
    if mode == 3 {
        // SAFETY: terminal synchronous exception probe with vectors installed.
        unsafe {
            asm!("brk #42", options(noreturn));
        }
    }
    crate::vm::check_mapping(u32::from(mode == 4));
    crate::check_heap();
    crate::traps::timer_test();
    crate::traps::start();
    crate::run(mode)
}
