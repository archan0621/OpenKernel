const HZ: u64 = 100;
pub const MAX_SLEEP: u32 = i32::MAX as u32;

// Signed modular comparison is unambiguous within half a counter cycle.
pub fn due(now: u32, deadline: u32) -> bool {
    now.wrapping_sub(deadline) as i32 >= 0
}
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
pub fn advance(n: u64) -> u32 {
    // SAFETY: sole non-nested timer interrupt writer on this CPU.
    unsafe {
        CLOCK.0 = CLOCK.0.saturating_add(n);
        CLOCK.0 as u32
    }
}
#[cfg(not(test))]
pub fn irq_millis() -> u64 {
    // SAFETY: masking local interrupts excludes the only writer.
    crate::platform::critical(|| unsafe { (*(&raw const CLOCK)).elapsed() })
}

#[test]
fn rollover() {
    let mut clock = Clock(u64::from(u32::MAX) - 1);
    let before = clock.elapsed();
    assert_eq!(clock.event() as u32, u32::MAX);
    assert_eq!(clock.event() as u32, 0);
    assert_eq!(clock.elapsed(), before + 20);
    for now in [0, 1, u32::MAX - 1, u32::MAX] {
        assert!(due(now, now));
        for delay in [1, 2, MAX_SLEEP] {
            let deadline = now.wrapping_add(delay);
            assert!(!due(now, deadline));
            assert!(!due(deadline.wrapping_sub(1), deadline));
            assert!(due(deadline, deadline));
            assert!(due(deadline.wrapping_add(1), deadline));
        }
    }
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
