#![no_std]
extern crate alloc;
mod channel;
pub mod clock;
#[cfg(feature = "clock-bd")]
mod clock_bd;
#[cfg(feature = "clock-compare")]
mod clock_bench;
mod demo;
pub mod heap;
#[cfg(target_arch = "aarch64")]
#[path = "arch/arm64/virt.rs"]
mod platform;
mod scheduler;
pub mod shot;
mod task;
pub mod time;
mod timer;
#[cfg(feature = "timer-test")]
mod timer_test;
#[cfg(target_arch = "aarch64")]
#[path = "arch/arm64/traps.rs"]
mod traps;

pub mod boot;
#[cfg(target_arch = "x86")]
#[path = "arch/x86/multiboot.rs"]
mod multiboot;
pub mod pages;
#[cfg(target_arch = "x86")]
#[path = "arch/x86/paging.rs"]
mod paging;
#[cfg(target_arch = "aarch64")]
#[path = "arch/arm64/paging.rs"]
mod paging;
mod vm;

static mut BOOT: Option<boot::BootInfo> = None;

mod console;
#[cfg(target_arch = "x86")]
#[path = "font/font.rs"]
mod font;
use console::Output;
use core::fmt::Write;
#[cfg(target_arch = "x86")]
#[path = "arch/x86/pc.rs"]
mod platform;
#[cfg(target_arch = "x86")]
#[path = "arch/x86/traps.rs"]
mod traps;
use console::write;

#[cfg(target_arch = "x86")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kernel_main(magic: u32, ptr: *const u8, mode: u32) -> ! {
    assert_eq!(magic, 0x36d76289);
    platform::init();
    write("Rust entry OK\n");
    // SAFETY: single boot writer, before IRQ enable; NASM forwards the original GRUB pointer.
    unsafe {
        let info = multiboot::load(ptr).expect("invalid boot data");
        platform::display(info.display);
        BOOT = Some(info);
    }
    assert!(boot::Phys(1 << 32).address().is_none());
    write("Boot map OK\n");
    if mode == 2 {
        panic!("probe");
    }
    traps::gdt_init();
    traps::idt_init();
    if mode == 3 {
        // SAFETY: dedicated terminal probe with IDT installed.
        unsafe {
            core::arch::asm!("ud2", options(noreturn));
        }
    }
    check_pages();
    paging::vmm_init();
    clock::init();
    vm::check_mapping(u32::from(mode == 4));
    check_heap();
    run(mode);
}

fn check_pages() {
    use pages::*;
    pmm_init();
    let free = pmm_get_free_pages();
    let frames = [pmm_alloc_page(), pmm_alloc_page(), pmm_alloc_page()];
    assert_eq!(pmm_get_free_pages() + 3, free);
    write("Allocated 3 pages\n");
    for p in frames {
        assert!(!p.is_null() && pmm_free_page(p));
    }
    assert_eq!(free, pmm_get_free_pages());
    let _ = writeln!(Output, "Freed 3 pages\nPage balance OK free={free}");
}

fn check_heap() {
    use heap::*;
    kmalloc_init();
    let a = kmalloc(32);
    let b = kmalloc(40);
    let c = kmalloc(8192);
    for p in [a, b, c] {
        assert!(!p.is_null() && p.addr() % 16 == 0);
    }
    assert!(kmalloc(0).is_null() && kmalloc(usize::MAX).is_null());
    let _ = writeln!(Output, "Allocated 8192 bytes used={}", kmalloc_used_bytes());
    assert!(kfree(a) && kfree(b) && kfree(c));
    assert!(!kfree(a));
    write("Double free correctly detected\n");
    let x = kmalloc(64);
    let y = kmalloc(64);
    let z = kmalloc(64);
    assert_eq!(x, a);
    assert!(!y.is_null() && !z.is_null());
    assert!(kfree(y) && kfree(x) && kfree(z));
    let merged = kmalloc(192);
    assert_eq!(merged, x);
    assert!(kfree(merged));
    assert_eq!(kmalloc_used_bytes(), 0);
    write("Heap reuse OK\n");
}

fn run(mode: u32) -> ! {
    #[cfg(feature = "timer-test")]
    if mode >= 7 {
        timer_test::run(mode);
    }
    timer::start();
    if mode == 1 {
        clock::probe();
    }
    task::task_init();
    scheduler::scheduler_init();
    #[cfg(feature = "clock-bd")]
    if mode == 6 {
        clock_bd::run();
    }
    #[cfg(feature = "clock-compare")]
    if mode == 5 {
        clock_bench::run();
    }
    demo::demo_start(mode);
    loop {
        scheduler::reap_previous();
        platform::cpu_idle();
    }
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    for byte in b"PANIC Rust halt\n" {
        platform::serial(*byte);
    }
    loop {
        platform::halt();
    }
}
