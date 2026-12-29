#![no_std]
extern crate alloc;
mod channel;
mod demo;
pub mod heap;
mod scheduler;
mod task;
pub mod time;

pub mod boot;
#[path = "arch/x86/multiboot.rs"]
mod multiboot;
pub mod pages;
#[path = "arch/x86/paging.rs"]
mod paging;
mod vm;

static mut BOOT: Option<boot::BootInfo> = None;

mod console;
#[path = "arch/x86/pc.rs"]
mod pc;
#[path = "arch/x86/traps.rs"]
mod traps;
use console::write;

#[unsafe(no_mangle)]
pub unsafe extern "C" fn rust_boot(magic: u32, panic_test: u32, ptr: *const u8) -> u32 {
    assert_eq!(magic, 0x36d76289);
    pc::init();
    write("Rust entry OK\n");
    // SAFETY: single boot writer, before IRQ enable; C forwards the original GRUB pointer.
    unsafe {
        let info = multiboot::load(ptr).expect("invalid boot data");
        pc::display(info.display);
        BOOT = Some(info);
    }
    assert!(boot::Phys(1 << 32).address().is_none());
    write("Boot map OK\n");
    if panic_test != 0 {
        panic!("probe");
    }
    !magic
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    for byte in b"PANIC Rust halt\n" {
        pc::serial(*byte);
    }
    loop {
        // SAFETY: terminal path in ring zero, no further work is scheduled.
        unsafe { core::arch::asm!("cli; hlt") }
    }
}
