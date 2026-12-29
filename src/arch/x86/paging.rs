use crate::{boot::Phys, pages::*, vm::Virt};
use core::arch::asm;
pub const TEST: Virt = Virt(0xc0000000);
#[repr(align(4096))]
struct Directory([usize; 1024]);
static mut ROOT: Directory = Directory([0; 1024]);

#[unsafe(no_mangle)]
extern "C" fn vmm_get_current_page_dir() -> *const Directory {
    &raw const ROOT
}

fn entry(va: Virt, create: bool) -> Option<*mut usize> {
    // SAFETY: boot-only access to the permanent directory. All child frames
    // come from the low identity window. Publish only initialized tables.
    unsafe {
        let dir = &raw mut ROOT.0[va.0 >> 22];
        let mut table = dir.read_volatile() & !4095;
        if table == 0 {
            if !create {
                return None;
            }
            let page = pmm_alloc_page();
            if page.is_null() {
                return None;
            }
            page.write_bytes(0, PAGE);
            table = page.addr();
            dir.write_volatile(table | 3);
        }
        Some((table as *mut usize).add((va.0 >> 12) & 1023))
    }
}

pub fn map(va: Virt, pa: Phys) -> bool {
    let Some(addr) = pa.address() else {
        return false;
    };
    if va.0 == 0 || (va.0 | addr) % PAGE != 0 {
        return false;
    }
    let Some(slot) = entry(va, true) else {
        return false;
    };
    // SAFETY: slot belongs to this boot CPU. A new table is empty, so
    // rejection of an existing leaf never leaves an allocated child.
    unsafe {
        if slot.read_volatile() & 1 != 0 {
            return false;
        }
        slot.write_volatile(addr | 3);
        asm!("invlpg [{}]",in(reg)va.0);
    }
    true
}

pub fn lookup(va: Virt) -> Option<Phys> {
    // SAFETY: table storage stays live for this single CPU lookup.
    let value = unsafe { entry(va, false)?.read_volatile() };
    (value & 1 != 0).then_some(Phys(((value & !4095) | (va.0 & 4095)) as u64))
}

pub fn unmap(va: Virt) -> bool {
    if va.0 % PAGE != 0 || lookup(va).is_none() {
        return false;
    }
    // SAFETY: boot-only test mapping. Invalidate before releasing an empty table.
    unsafe {
        entry(va, false).unwrap().write_volatile(0);
        let dir = &raw mut ROOT.0[va.0 >> 22];
        let table = (dir.read_volatile() & !4095) as *mut usize;
        let empty = (0..1024).all(|i| table.add(i).read_volatile() & 1 == 0);
        if empty {
            dir.write_volatile(0);
        }
        asm!("invlpg [{}]",in(reg)va.0);
        if empty {
            assert!(pmm_free_page(table.cast()));
        }
    }
    true
}

#[unsafe(no_mangle)]
pub extern "C" fn vmm_init() {
    for addr in (PAGE..128 * 1024 * 1024).step_by(PAGE) {
        assert!(map(Virt(addr), Phys(addr as u64)));
    }
    // SAFETY: immutable boot record; map the validated PC display before PG.
    if let Some(fb) = unsafe { (*(&raw const crate::BOOT)).as_ref().unwrap().display } {
        if let Some((base, pitch)) = crate::pc::layout(Some(fb)) {
            for addr in ((base & !4095)..base + pitch * 400).step_by(PAGE) {
                if lookup(Virt(addr)).is_none() {
                    assert!(map(Virt(addr), Phys(addr as u64)));
                }
            }
        }
    }
    // SAFETY: low kernel, stack, page tables and VGA remain identity mapped.
    unsafe {
        asm!("mov cr3, {root}","mov eax, cr0","or eax, 0x80000000","mov cr0, eax",root=in(reg)&raw const ROOT,out("eax")_);
    }
}

pub fn probe(va: Virt) {
    // SAFETY: intentional terminal hardware fault, no Rust reference is constructed.
    unsafe {
        asm!("mov eax, [{}]",in(reg)va.0,out("eax")_);
    }
}
