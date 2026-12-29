use crate::boot::{BootInfo, Phys};
pub const PAGE: usize = 4096;
const RESERVED: u8 = 0;
const FREE: u8 = 1;
const OWNED: u8 = 2;

pub struct Pages<const N: usize> {
    base: usize,
    state: [u8; N],
    pub free: usize,
    pub total: usize,
}
impl<const N: usize> Pages<N> {
    pub const fn new(base: usize) -> Self {
        Self {
            base,
            state: [RESERVED; N],
            free: 0,
            total: 0,
        }
    }
    pub fn init(&mut self, info: &BootInfo) {
        assert_eq!(self.base % PAGE, 0);
        let base = self.base as u64;
        let end = base.checked_add((N * PAGE) as u64).unwrap();
        self.state.fill(RESERVED);
        for usable in [true, false] {
            for r in info.regions().iter().filter(|r| r.usable == usable) {
                let lo = r.start.0.clamp(base, end) - base;
                let hi = r.end.0.clamp(base, end) - base;
                let p = PAGE as u64;
                let (first, last, value) = if usable {
                    (lo.div_ceil(p), hi / p, FREE)
                } else {
                    (lo / p, hi.div_ceil(p), RESERVED)
                };
                if first < last {
                    self.state[first as usize..last as usize].fill(value);
                }
            }
        }
        if self.base == 0 {
            self.state[0] = RESERVED;
        }
        self.free = self.state.iter().filter(|&&s| s == FREE).count();
        self.total = self.free;
    }

    pub fn take(&mut self, n: usize) -> Option<Phys> {
        if n == 0 || n > self.free {
            return None;
        }
        let mut run = 0;
        for i in 0..N {
            run = if self.state[i] == FREE { run + 1 } else { 0 };
            if run == n {
                let first = i + 1 - n;
                let addr = self.base.checked_add(first.checked_mul(PAGE)?)?;
                self.state[first..=i].fill(OWNED);
                self.free -= n;
                return Some(Phys(addr as u64));
            }
        }
        None
    }

    pub fn release(&mut self, addr: usize, n: usize) -> bool {
        if n == 0 || addr < self.base || addr % PAGE != 0 {
            return false;
        }
        let first = (addr - self.base) / PAGE;
        let Some(span) = self.state.get_mut(first..first.saturating_add(n)) else {
            return false;
        };
        if !span.iter().all(|&s| s == OWNED) {
            return false;
        }
        span.fill(FREE);
        self.free += n;
        true
    }
}

#[cfg(not(test))]
mod runtime {
    use super::*;
    use crate::pc::critical;
    // The legacy VMM identity maps only the first 16 MiB.
    static mut POOL: Pages<4096> = Pages::new(0);
    fn with<R>(f: impl FnOnce(&mut Pages<4096>) -> R) -> R {
        // SAFETY: single CPU, no nesting, no callback blocks or returns a pool borrow.
        critical(|| unsafe { f(&mut *(&raw mut POOL)) })
    }
    #[unsafe(no_mangle)]
    extern "C" fn pmm_init(_: u32, _: *const u8) {
        // SAFETY: initialized once before PMM, never mutated after boot.
        let info = unsafe { (*(&raw const crate::BOOT)).as_ref().unwrap() };
        with(|p| p.init(info));
    }
    #[unsafe(no_mangle)]
    pub extern "C" fn pmm_alloc_pages(n: usize) -> *mut u8 {
        with(|p| p.take(n)).and_then(Phys::address).unwrap_or(0) as *mut u8
    }
    #[unsafe(no_mangle)]
    pub extern "C" fn pmm_alloc_page() -> *mut u8 {
        pmm_alloc_pages(1)
    }
    #[unsafe(no_mangle)]
    pub extern "C" fn pmm_free_pages_range(ptr: *mut u8, n: usize) -> bool {
        with(|p| p.release(ptr.addr(), n))
    }
    #[unsafe(no_mangle)]
    pub extern "C" fn pmm_free_page(ptr: *mut u8) -> bool {
        pmm_free_pages_range(ptr, 1)
    }
    #[unsafe(no_mangle)]
    pub extern "C" fn pmm_get_free_pages() -> usize {
        with(|p| p.free)
    }
    #[unsafe(no_mangle)]
    pub extern "C" fn pmm_total_pages() -> usize {
        with(|p| p.total)
    }
}
#[cfg(not(test))]
pub use runtime::*;

#[test]
fn holes_and_exhaustion() {
    let mut map = BootInfo::new();
    map.add(8193, 1, false).unwrap();
    map.add(1, 16383, true).unwrap();
    map.add(6 * 4096, 8192, true).unwrap();
    map.add(1 << 32, 4096, true).unwrap();
    let mut pages = Pages::<8>::new(0);
    pages.init(&map);
    assert_eq!(pages.total, 4);
    assert_eq!(pages.take(2), Some(Phys(24576)));
    assert_eq!(pages.take(1), Some(Phys(4096)));
    assert_eq!(pages.take(1), Some(Phys(12288)));
    assert_eq!(pages.take(1), None);
    assert!(!pages.release(4097, 1));
    assert!(!pages.release(4096, 2));
    assert!(pages.release(4096, 1));
    assert!(!pages.release(4096, 1));
}
