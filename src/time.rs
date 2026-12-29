const HZ: u64 = 100;
pub fn millis(ticks: u64) -> u64 {
    ticks.saturating_mul(1000 / HZ)
}
pub fn sleep_ticks(ms: u32) -> u32 {
    (u64::from(ms) * HZ).div_ceil(1000) as u32
}

#[derive(Default)]
pub struct Clock(u64);
impl Clock {
    pub fn event(&mut self) -> u64 {
        self.0 = self.0.saturating_add(1);
        self.0
    }
    pub fn elapsed(&self) -> u64 {
        millis(self.0)
    }
}

#[cfg(not(test))]
static mut CLOCK: Clock = Clock(0);
#[cfg(not(test))]
pub fn ticks() -> u64 {
    // SAFETY: local IRQ masking excludes the timer writer.
    crate::platform::critical(|| unsafe { CLOCK.0 })
}
#[cfg(not(test))]
pub fn tick() -> u64 {
    // SAFETY: only called in a non-nested timer interrupt on one CPU.
    unsafe { (*(&raw mut CLOCK)).event() }
}
#[cfg(not(test))]
pub fn elapsed() -> u64 {
    // SAFETY: masking local interrupts excludes the only writer.
    crate::platform::critical(|| unsafe { (*(&raw const CLOCK)).elapsed() })
}

#[test]
fn boundaries() {
    assert_eq!(
        [0, 1, 9, 10, 11, 1000, u32::MAX].map(|ms| sleep_ticks(ms)),
        [0, 1, 1, 1, 2, 100, 429496730]
    );
    let mut clock = Clock(u64::MAX - 1);
    let prev = clock.elapsed();
    clock.event();
    clock.event();
    assert!(clock.elapsed() >= prev);
    assert_eq!(millis(100), 1000);
}
