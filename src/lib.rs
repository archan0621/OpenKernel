#![no_std]

unsafe extern "C" {
    fn console_puts(text: *const core::ffi::c_char);
}

fn print(s: &core::ffi::CStr) {
    // SAFETY: the console is initialized by C and does not retain the string.
    unsafe { console_puts(s.as_ptr()) }
}

#[unsafe(no_mangle)]
pub extern "C" fn rust_boot(magic: u32, panic_test: u32) -> u32 {
    assert_eq!(magic, 0x36d76289);
    print(c"Rust entry OK\n");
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
