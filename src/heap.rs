use core::alloc::Layout;

// Keep metadata outside caller memory. Gaps between sorted live spans
// are free blocks; removing a span automatically joins adjacent gaps.
#[derive(Clone, Copy, Default)]
struct Span {
    start: usize,
    end: usize,
}
struct Heap {
    arena: Span,
    live: [Span; 256],
    count: usize,
}
impl Heap {
    const fn new() -> Self {
        let zero = Span { start: 0, end: 0 };
        Self {
            arena: zero,
            live: [zero; 256],
            count: 0,
        }
    }
    fn take(&mut self, size: usize, align: usize) -> Option<usize> {
        if size == 0 || self.count == self.live.len() {
            return None;
        }
        let layout = Layout::from_size_align(size, align).ok()?;
        let mut cursor = self.arena.start;
        for i in 0..=self.count {
            let next = if i == self.count {
                self.arena
            } else {
                self.live[i]
            };
            let limit = if i == self.count {
                self.arena.end
            } else {
                next.start
            };
            let start = cursor.checked_next_multiple_of(layout.align())?;
            let end = start.checked_add(layout.size())?;
            if end <= limit {
                self.live.copy_within(i..self.count, i + 1);
                self.live[i] = Span { start, end };
                self.count += 1;
                return Some(start);
            }
            cursor = next.end;
        }
        None
    }
    fn release(&mut self, addr: usize) -> bool {
        let Some(i) = self.live[..self.count].iter().position(|s| s.start == addr) else {
            return false;
        };
        self.live.copy_within(i + 1..self.count, i);
        self.count -= 1;
        true
    }
    fn used(&self) -> usize {
        self.live[..self.count]
            .iter()
            .map(|s| s.end - s.start)
            .sum()
    }
}

#[cfg(not(test))]
mod runtime {
    use super::*;
    use crate::{console::write, pages::*, platform::critical};
    use alloc::boxed::Box;
    use core::alloc::GlobalAlloc;

    static mut HEAP: Heap = Heap::new();
    fn with<R>(f: impl FnOnce(&mut Heap) -> R) -> R {
        // SAFETY: callbacks never allocate or block; masking IRQs excludes preemption.
        critical(|| unsafe { f(&mut *(&raw mut HEAP)) })
    }

    struct Allocator;
    #[global_allocator]
    static ALLOC: Allocator = Allocator;
    // SAFETY: live spans never overlap, honor Layout, and are backed by
    // permanent mapped frames. No heap access before init can succeed.
    unsafe impl GlobalAlloc for Allocator {
        unsafe fn alloc(&self, l: Layout) -> *mut u8 {
            allocate(l.size(), l.align())
        }
        unsafe fn dealloc(&self, p: *mut u8, _: Layout) {
            kfree(p);
        }
    }
    fn allocate(n: usize, a: usize) -> *mut u8 {
        with(|h| h.take(n, a)).unwrap_or(0) as *mut u8
    }

    pub fn kmalloc_init() {
        let start = pmm_alloc_pages(64).addr();
        assert_ne!(start, 0);
        with(|h| {
            assert_eq!(h.arena.end, 0);
            h.arena = Span {
                start,
                end: start.checked_add(64 * PAGE).unwrap(),
            };
        });
        let value = Box::new(41u64);
        assert_eq!(*core::hint::black_box(&value).as_ref(), 41);
        assert!(kmalloc_used_bytes() >= 8);
        drop(value);
        assert_eq!(kmalloc_used_bytes(), 0);
        write("Box release OK\n");
    }
    pub fn kmalloc(n: usize) -> *mut u8 {
        allocate(n, 16)
    }
    pub fn kfree(ptr: *mut u8) -> bool {
        with(|h| h.release(ptr.addr()))
    }
    pub fn kmalloc_used_bytes() -> usize {
        with(|h| h.used())
    }
}
#[cfg(not(test))]
pub use runtime::*;

#[test]
fn metadata_exhaustion_and_overflow() {
    let mut heap = Heap::new();
    assert_eq!(heap.take(1, 1), None);
    heap.arena = Span {
        start: 4096,
        end: 12288,
    };
    for i in 0..256 {
        assert_eq!(heap.take(1, 16), Some(4096 + i * 16));
    }
    assert_eq!(heap.take(1, 1), None);
    assert_eq!(heap.used(), 256);
    assert!(heap.release(8192 - 16));
    assert_eq!(heap.take(16, 16), Some(8192 - 16));
    assert_eq!(heap.used(), 271);
    for i in (0..256).rev() {
        assert!(heap.release(4096 + i * 16));
    }
    assert_eq!(heap.used(), 0);
    heap.arena = Span {
        start: usize::MAX - 7,
        end: usize::MAX,
    };
    assert_eq!(heap.take(1, 16), None);
    assert_eq!(heap.take(8, 1), None);
    assert_eq!(heap.count, 0);
}

#[test]
fn layouts_and_coalescing() {
    let mut heap = Heap::new();
    heap.arena = Span {
        start: 4096,
        end: 4096 + 8192,
    };
    assert_eq!(heap.take(0, 16), None);
    assert_eq!(heap.take(usize::MAX, 16), None);
    assert_eq!(heap.take(32, 3), None);
    assert_eq!(heap.take(32, 16), Some(4096));
    assert_eq!(heap.take(40, 64), Some(4160));
    assert_eq!(heap.take(32, 16), Some(4128));
    assert!(!heap.release(4129));
    for p in [4128, 4096, 4160] {
        assert!(heap.release(p));
    }
    assert!(!heap.release(4096));
    assert_eq!(heap.used(), 0);
    assert_eq!(heap.take(8192, 4096), Some(4096));
    assert_eq!(heap.take(1, 1), None);
}
