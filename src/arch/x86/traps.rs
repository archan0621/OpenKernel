use crate::pc::{out, serial};

#[unsafe(no_mangle)]
extern "C" fn scheduler_irq_handler(frame: usize) -> usize {
    crate::scheduler::schedule(frame, crate::pc::pc_timer_event())
}
use core::{
    arch::asm,
    fmt::Write,
    mem::{offset_of, size_of},
};

#[repr(C, packed)]
struct Descriptor {
    limit: u16,
    base: *const u64,
}
#[repr(C)]
pub struct Frame {
    segments: [u32; 4],
    regs: [u32; 8],
    vector: u32,
    error: u32,
    ip: u32,
    cs: u32,
    flags: u32,
}
const _: () = {
    assert!(size_of::<Descriptor>() == 6 && size_of::<u64>() == 8);
    assert!(
        size_of::<Frame>() == 68 && offset_of!(Frame, vector) == 48 && offset_of!(Frame, ip) == 56
    );
};

static GDT: [u64; 3] = [0, 0xcf9b000000ffff, 0xcf93000000ffff];
static mut IDT: [u64; 256] = [0; 256];

pub unsafe fn initial(top: *mut u8, start: extern "C" fn()) -> usize {
    assert_eq!(top.addr() % 16, 0);
    // SAFETY: caller grants a fresh stack. Leave one return slot so ESP
    // matches cdecl entry after pop segments, popa and iretd.
    unsafe {
        let frame = top.sub(4 + size_of::<Frame>()).cast::<Frame>();
        frame.write(Frame {
            segments: [16; 4],
            regs: [0; 8],
            vector: 32,
            error: 0,
            ip: start as usize as u32,
            cs: 8,
            flags: 0x202,
        });
        frame.addr()
    }
}
unsafe extern "C" {
    fn gdt_flush(desc: &Descriptor);
    fn idt_flush(desc: &Descriptor);
    static isr_table: [u32; 32];
    static irq_table: [u32; 16];
}

#[unsafe(no_mangle)]
extern "C" fn gdt_init() {
    // SAFETY: permanent flat segments, accessed bits already set, selectors 8/16 match NASM.
    unsafe {
        gdt_flush(&Descriptor {
            limit: 23,
            base: GDT.as_ptr(),
        });
    }
}

#[unsafe(no_mangle)]
extern "C" fn idt_init() {
    idt_disable_interrupts();
    // SAFETY: sole boot writer; NASM emits 32 exception and 16 IRQ addresses.
    unsafe {
        for (i, &addr) in isr_table.iter().chain(irq_table.iter()).enumerate() {
            IDT[i] = u64::from(addr & 65535) | 0x8e0000080000 | (u64::from(addr >> 16) << 48);
        }
        idt_flush(&Descriptor {
            limit: 2047,
            base: (&raw const IDT).cast(),
        });
    }
    crate::pc::timer_init();
}

#[unsafe(no_mangle)]
extern "C" fn idt_enable_interrupts() {
    // SAFETY: C scheduler calls only with valid tables and stack.
    unsafe {
        asm!("sti");
    }
}
#[unsafe(no_mangle)]
extern "C" fn idt_disable_interrupts() {
    // SAFETY: ring zero; callers own restoration.
    unsafe {
        asm!("cli");
    }
}
struct Emergency;
impl Write for Emergency {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        for b in s.bytes() {
            serial(b);
        }
        Ok(())
    }
}

#[unsafe(no_mangle)]
extern "C" fn idt_handler(frame: &Frame) -> ! {
    let _ = writeln!(
        Emergency,
        "EXCEPTION vector={} ip={:#010x} error={:#x}",
        frame.vector, frame.ip, frame.error
    );
    loop {
        // SAFETY: interrupt gate cleared IF; unrecoverable kernel fault.
        unsafe {
            asm!("hlt");
        }
    }
}

#[unsafe(no_mangle)]
extern "C" fn irq_handler(frame: &Frame) {
    if frame.vector >= 40 {
        out(160, 32);
    }
    out(32, 32);
}
