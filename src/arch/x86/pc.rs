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
    pub fn pc_timer_event() -> u32 {
        out(0x20, 0x20);
        let tick = crate::time::tick();
        if tick == 1 {
            assert_eq!(crate::time::elapsed(), 10);
        }
        tick as u32
    }
    pub fn cpu_idle() {
        // SAFETY: IF is enabled by contract on return. STI defers IRQs
        // through HLT so a pending event cannot slip between them.
        unsafe {
            asm!("cli; sti; hlt");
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
