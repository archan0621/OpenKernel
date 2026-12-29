#![no_std]

pub mod boot;
#[path = "arch/x86/multiboot.rs"]
mod multiboot;

static mut BOOT: Option<boot::BootInfo> = None;

unsafe extern "C" {
    fn console_puts(text: *const core::ffi::c_char);
}

fn print(s: &core::ffi::CStr) {
    // SAFETY: the console is initialized by C and does not retain the string.
    unsafe { console_puts(s.as_ptr()) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn rust_boot(magic: u32, panic_test: u32, ptr: *const u8) -> u32 {
    assert_eq!(magic, 0x36d76289);
    print(c"Rust entry OK\n");
    // SAFETY: single boot writer, before IRQ enable; C forwards the original GRUB pointer.
    unsafe {
        BOOT = Some(multiboot::load(ptr).expect("invalid boot data"));
    }
    assert!(boot::Phys(1 << 32).address().is_none());
    print(c"Boot map OK\n");
    if panic_test != 0 {
        panic!("probe");
    }
    !magic
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    print(c"PANIC Rust halt\n");
    loop {
        // SAFETY: terminal path in ring zero, no further work is scheduled.
        unsafe { core::arch::asm!("cli; hlt") }
    }
}
