use crate::{boot::Phys, console::write, pages::*, paging::*};

#[derive(Clone, Copy)]
pub struct Virt(pub usize);

pub fn check_mapping(fault: u32) {
    let before = pmm_get_free_pages();
    let page = pmm_alloc_page();
    assert!(!page.is_null());
    let phys = Phys(page.addr() as u64);
    assert!(!map(Virt(TEST.0 + 1), phys));
    assert!(!map(TEST, Phys(phys.0 + 1)));
    assert!(!map(TEST, Phys(1 << 32)));
    assert!(!map(Virt(0), phys));
    assert_eq!(pmm_get_free_pages(), before - 1);
    assert!(map(TEST, phys));
    let free = pmm_get_free_pages();
    assert!(!map(TEST, phys));
    assert_eq!(free, pmm_get_free_pages());
    assert_eq!(lookup(TEST), Some(phys));
    assert_eq!(
        lookup(Virt(TEST.0 + PAGE - 1)),
        Some(Phys(phys.0 + PAGE as u64 - 1))
    );
    let neighbor = Virt(TEST.0 + PAGE);
    assert!(map(neighbor, phys));
    assert!(!unmap(Virt(TEST.0 + 1)));
    assert!(unmap(neighbor));
    assert_eq!(pmm_get_free_pages(), free);
    // SAFETY: both addresses alias our one owned frame; no live references.
    unsafe {
        (TEST.0 as *mut u8).write_volatile(37);
        assert_eq!(page.read_volatile(), 37);
    }
    write("Physical address lookup successful\n");
    assert!(unmap(TEST));
    assert!(lookup(TEST).is_none());
    assert!(!unmap(TEST));
    assert!(pmm_free_page(page));
    assert_eq!(before, pmm_get_free_pages());
    write("Successfully unmapped page\n");
    if fault != 0 {
        probe(TEST);
        panic!("missing fault");
    }
}
