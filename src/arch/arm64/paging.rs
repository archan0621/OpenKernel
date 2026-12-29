use crate::{boot::Phys, pages::PAGE, vm::Virt};
use core::arch::asm;

#[repr(align(4096))]
struct Table([u64; 512]);
static mut ROOT: Table = Table([0; 512]);
static mut DEVICES: Table = Table([0; 512]);
static mut RAM: Table = Table([0; 512]);
static mut SCRATCH: Table = Table([0; 512]);
const ACCESS: u64 = 1 << 10;
const NORMAL: u64 = ACCESS | (3 << 8);
const DEVICE: u64 = ACCESS | (1 << 2) | (3 << 53);
pub const TEST: Virt = Virt(0x60000000);

pub fn vmm_init() {
    // SAFETY: boot CPU exclusively constructs permanent aligned tables.
    // Every instruction and stack address remains identity mapped.
    unsafe {
        let end = (*(&raw const crate::BOOT))
            .as_ref()
            .unwrap()
            .regions()
            .iter()
            .find(|r| r.usable && r.start.0 == 0x40000000)
            .unwrap()
            .end
            .address()
            .unwrap();
        ROOT.0[0] = (&raw const DEVICES).addr() as u64 | 3;
        ROOT.0[1] = (&raw const RAM).addr() as u64 | 3;
        for addr in [0x08000000usize, 0x09000000] {
            DEVICES.0[addr >> 21] = addr as u64 | DEVICE | 1;
        }
        for addr in (0x40000000..end).step_by(1 << 21) {
            RAM.0[(addr >> 21) & 511] = addr as u64 | NORMAL | 1;
        }
        RAM.0[256] = (&raw const SCRATCH).addr() as u64 | 3;
        // MAIR: WB normal, nGnRnE device. TTBR0: 39-bit VA, 4 KiB granule.
        asm!("dsb sy","msr mair_el1, {mair}","msr tcr_el1, {tcr}",
             "msr ttbr0_el1, {root}","isb","tlbi vmalle1","dsb sy","isb",
             "mrs x9, sctlr_el1","orr x9,x9,#1","msr sctlr_el1,x9","isb",
             mair=in(reg)0xffu64,tcr=in(reg)0x803519u64,root=in(reg)&raw const ROOT,out("x9")_);
    }
}

fn slot(va: Virt) -> Option<*mut u64> {
    let offset = va.0.checked_sub(TEST.0)?;
    if offset >= 512 * PAGE {
        return None;
    }
    // SAFETY: index below 512, static storage.
    Some(unsafe { &raw mut SCRATCH.0[offset / PAGE] })
}
fn update(va: Virt, value: u64) -> bool {
    let Some(entry) = slot(va) else {
        return false;
    };
    if va.0 % PAGE != 0 {
        return false;
    }
    // SAFETY: boot CPU only. Never replace a valid mapping in place;
    // publish writes before invalidation and synchronize before reuse.
    unsafe {
        if (entry.read_volatile() == 0) == (value == 0) {
            return false;
        }
        entry.write_volatile(value);
        asm!("dsb ishst","tlbi vaae1, {}","dsb ish","isb",in(reg)va.0>>12);
    }
    true
}
pub fn map(va: Virt, pa: Phys) -> bool {
    pa.0 < 1 << 32 && pa.0 % 4096 == 0 && update(va, pa.0 | NORMAL | 3)
}
pub fn lookup(va: Virt) -> Option<Phys> {
    // SAFETY: slot is a checked pointer into permanent table storage.
    let entry = unsafe { slot(va)?.read_volatile() };
    (entry & 1 != 0).then_some(Phys((entry & 0xfffff000) | (va.0 as u64 & 4095)))
}
pub fn unmap(va: Virt) -> bool {
    update(va, 0)
}
pub fn probe(va: Virt) {
    // SAFETY: negative test intentionally traps on a removed mapping.
    unsafe {
        asm!("ldr x9,[{}]",in(reg)va.0,out("x9")_);
    }
}
