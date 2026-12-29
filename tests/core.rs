#[path = "../src/boot.rs"]
pub mod boot;
#[path = "../src/channel.rs"]
mod channel;
#[path = "../src/clock.rs"]
pub mod clock;

#[test]
fn clock_plan() {
    for (hz, factor) in [
        (100_000_000, Some(10)),
        (62_500_000, Some(16)),
        (1_000_000_000, Some(1)),
        (24_000_000, None),
        (100_000_001, None),
        (u32::MAX as u64, None),
    ] {
        let e = clock::Epoch::new(hz, u64::MAX, 64).unwrap();
        assert_eq!(e.factor(), factor);
        for d in [0, 1, 2, hz, e.limit()] {
            let t = e.sample(e.origin().wrapping_add(d)).unwrap();
            assert_eq!(
                t.ns().0,
                (u128::from(d) * 1_000_000_000 / u128::from(hz)) as u64
            );
        }
        assert!(e.sample(e.limit()).is_none());
    }
}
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
