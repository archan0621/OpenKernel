pub struct Screen<const W: usize, const H: usize> {
    cells: [[u8; W]; H],
    x: usize,
    y: usize,
}
impl<const W: usize, const H: usize> Screen<W, H> {
    pub const fn new() -> Self {
        Self {
            cells: [[b' '; W]; H],
            x: 0,
            y: 0,
        }
    }
    pub fn put(&mut self, b: u8, mut draw: impl FnMut(usize, usize, u8)) {
        match b {
            b'\r' => self.x = 0,
            b'\n' => self.x = W,
            b'\t' => self.x = (self.x + 4) & !3,
            _ => {
                self.cells[self.y][self.x] = b;
                draw(self.x, self.y, b);
                self.x += 1;
            }
        }
        if self.x >= W {
            self.x = 0;
            self.y += 1;
            if self.y == H {
                self.y -= 1;
                self.cells.copy_within(1.., 0);
                self.cells[self.y].fill(b' ');
                for (y, row) in self.cells.iter().enumerate() {
                    for (x, &byte) in row.iter().enumerate() {
                        draw(x, y, byte);
                    }
                }
            }
        }
    }
}

#[cfg(not(test))]
mod output {
    use super::Screen;
    use crate::pc;
    use core::fmt::Write;
    static mut SCREEN: Screen<80, 25> = Screen::new();

    #[unsafe(no_mangle)]
    extern "C" fn console_putc(b: u8) {
        pc::critical(|| {
            pc::serial(b);
            // SAFETY: interrupts masked on the sole CPU; faults use serial directly.
            unsafe { (*(&raw mut SCREEN)).put(b, pc::draw) }
        });
    }
    #[unsafe(no_mangle)]
    unsafe extern "C" fn console_puts(ptr: *const core::ffi::c_char) {
        // SAFETY: legacy callers supply live NUL-terminated strings.
        for &b in unsafe { core::ffi::CStr::from_ptr(ptr) }.to_bytes() {
            console_putc(b);
        }
    }

    pub fn write(s: &str) {
        for b in s.bytes() {
            console_putc(b);
        }
    }
    pub struct Output;
    impl Write for Output {
        fn write_str(&mut self, s: &str) -> core::fmt::Result {
            write(s);
            Ok(())
        }
    }
    #[unsafe(no_mangle)]
    extern "C" fn console_putu32(n: u32) {
        let _ = write!(Output, "{n}");
    }
}
#[cfg(not(test))]
pub use output::*;

#[test]
fn cursor() {
    let mut screen = Screen::<8, 2>::new();
    for &b in b"X\tabcdY\n" {
        screen.put(b, |_, _, _| {});
    }
    assert_eq!(&screen.cells[0], b"Y       ");
    assert_eq!(&screen.cells[1], b"        ");
}
