use crate::boot::Framebuffer;
#[cfg(not(test))]
pub const RAM_BASE: usize = 0;

pub fn layout(fb: Option<Framebuffer>) -> Option<(usize, usize)> {
    let f = fb?;
    let base = f.base.address()?;
    let pitch = f.pitch as usize;
    if f.depth != 32
        || base == 0
        || base % 4 != 0
        || pitch % 4 != 0
        || f.width < 640
        || f.height < 400
        || pitch < 2560
    {
        return None;
    }
    base.checked_add(pitch.checked_mul(400)?)?;
    Some((base, pitch))
}

#[cfg(not(test))]
mod hw {
    const HPET: usize = 0xfed00000;
    pub const CLOCK_NAME: &str = "hpet";
    fn read(offset: usize) -> u32 {
        // SAFETY: fixed QEMU PC device window mapped uncached at boot.
        unsafe { ((HPET + offset) as *const u32).read_volatile() }
    }
    pub fn clock_init() -> Option<(u64, u32)> {
        let caps = read(0);
        let period = u64::from(read(4));
        if caps == u32::MAX
            || caps & 0xff == 0
            || caps & 0x2000 == 0
            || !(1..=100_000_000).contains(&period)
            || 1_000_000_000_000_000 % period != 0
        {
            return None;
        }
        let hz = 1_000_000_000_000_000 / period;
        let config = read(0x10);
        if hz > u32::MAX as u64 || config & 2 != 0 {
            return None;
        }
        // SAFETY: own the main enable bit only; leave legacy PIT routing untouched.
        unsafe {
            ((HPET + 0x10) as *mut u32).write_volatile(config | 1);
        }
        if read(0x10) & 3 != 1 {
            return None;
        }
        let initial = counter();
        (0..64).any(|_| counter() != initial).then_some((hz, 64))
    }
    pub fn counter() -> u64 {
        // UC loads are ordered. Retry only on a torn low-word rollover.
        for _ in 0..3 {
            let hi = read(0xf4);
            let lo = read(0xf0);
            if hi == read(0xf4) {
                return (u64::from(hi) << 32) | u64::from(lo);
            }
        }
        panic!("unstable HPET")
    }
    pub fn halt() {
        // SAFETY: terminal ring-zero path.
        unsafe {
            core::arch::asm!("cli; hlt");
        }
    }
    pub fn timer_init() {
        // Remap both PICs and unmask only IRQ0. PIT channel 0, square wave.
        for (port, value) in [
            (0x20, 0x11),
            (0xa0, 0x11),
            (0x21, 32),
            (0xa1, 40),
            (0x21, 4),
            (0xa1, 2),
            (0x21, 1),
            (0xa1, 1),
            (0x21, 0xfe),
            (0xa1, 0xff),
        ] {
            out(port, value);
        }
        let divisor = 1193182u32 / 100;
        out(0x43, 0x36);
        out(0x40, divisor as u8);
        out(0x40, (divisor >> 8) as u8);
    }
    pub fn program(w: crate::shot::Write) {
        use crate::shot::Write;
        match w {
            Write::Off => out(0x43, 0x30),
            Write::Relative(n) => {
                assert!((2..=65536).contains(&n));
                out(0x43, 0x30);
                out(0x40, n as u8);
                out(0x40, (n >> 8) as u8);
            }
            _ => unreachable!(),
        }
    }
    pub fn cpu_idle() {
        // SAFETY: IF is enabled by contract on return. STI defers IRQs
        // through HLT so a pending event cannot slip between them.
        unsafe {
            asm!("cli; sti; hlt");
        }
    }
    #[cfg(feature = "timer-test")]
    pub fn probe_window() {
        // SAFETY: boot probe owns IF, no timer borrows survive the window.
        unsafe { asm!("sti", "nop", "nop", "cli") }
    }
    #[cfg(feature = "timer-test")]
    pub fn probe_idle() {
        // SAFETY: test owner enters masked. STI covers HLT; return masked.
        unsafe {
            asm!("sti", "hlt", "cli");
        }
    }
    use core::arch::asm;
    static mut DISPLAY: Option<(usize, usize)> = None;

    pub fn irq_masked() -> bool {
        let flags: u32;
        // SAFETY: balanced stack read of EFLAGS without changing IF.
        unsafe { asm!("pushfd", "pop {}", out(reg) flags) }
        flags & 512 == 0
    }

    pub fn critical<R>(f: impl FnOnce() -> R) -> R {
        let flags: u32;
        // SAFETY: ring zero, balanced stack, single CPU. No shared borrow
        // may survive a software switch inside the closure.
        unsafe {
            asm!("pushfd","pop {}","cli",out(reg)flags);
        }
        let result = f();
        if flags & 512 != 0 {
            // SAFETY: restore IF only when enabled on entry.
            unsafe {
                asm!("sti");
            }
        }
        result
    }

    pub fn out(port: u16, b: u8) {
        // SAFETY: privileged PC drivers own these ports.
        unsafe {
            asm!("out dx,al",in("dx")port,in("al")b);
        }
    }
    pub fn init() {
        out(0x3fb, 3);
    }
    pub fn serial(b: u8) {
        loop {
            let status: u8;
            // SAFETY: COM1 line status is read-only.
            unsafe {
                asm!("in al,dx",out("al")status,in("dx")0x3fdu16);
            }
            if status & 32 != 0 {
                break;
            }
        }
        out(0x3f8, b);
    }

    pub fn display(fb: Option<super::Framebuffer>) {
        // SAFETY: boot CPU before interrupts; immutable thereafter.
        unsafe {
            DISPLAY = super::layout(fb);
        }
        for y in 0..25 {
            for x in 0..80 {
                draw(x, y, b' ');
            }
        }
    }

    pub fn draw(x: usize, y: usize, b: u8) {
        // SAFETY: console limits coordinates to 80x25; boot owns the mapped
        // display, layout checks the byte stride and last address.
        unsafe {
            if let Some((base, pitch)) = DISPLAY {
                for (row, bits) in crate::font::FONT[usize::from(b & 127)].iter().enumerate() {
                    let line = base + (16 * y + row) * pitch + x * 32;
                    for col in 0..8 {
                        ((line + 4 * col) as *mut u32).write_volatile(
                            if bits & (128 >> col) != 0 {
                                0xffffff
                            } else {
                                0
                            },
                        );
                    }
                }
            } else {
                (0xb8000 as *mut u16)
                    .add(80 * y + x)
                    .write_volatile(0x700 | u16::from(b));
            }
        }
    }
}
#[cfg(not(test))]
pub use hw::*;

#[test]
fn padded_rows_and_vga() {
    let mut fb = Framebuffer {
        base: crate::boot::Phys(4096),
        pitch: 2688,
        width: 640,
        height: 400,
        depth: 32,
    };
    assert_eq!(layout(Some(fb)), Some((4096, 2688)));
    fb.pitch = 2556;
    assert_eq!(layout(Some(fb)), None);
    assert_eq!(layout(None), None);
}
