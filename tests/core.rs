#[path = "../src/boot.rs"]
pub mod boot;
#[path = "../src/channel.rs"]
mod channel;
#[path = "../src/console.rs"]
mod console;
#[path = "../src/arch/arm64/fdt.rs"]
mod fdt;
#[path = "../src/heap.rs"]
mod heap;
#[path = "../src/arch/x86/multiboot.rs"]
mod multiboot;
#[path = "../src/pages.rs"]
pub mod pages;
#[path = "../src/arch/x86/pc.rs"]
mod pc;
#[path = "../src/time.rs"]
mod time;
