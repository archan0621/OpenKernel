use crate::{clock, platform, shot::*, time};

pub struct Hardware;
impl Device for Hardware {
    fn read(&mut self) -> u64 {
        platform::counter()
    }
    fn write(&mut self, w: Write) {
        platform::program(w)
    }
    fn range(&self) -> (u64, u32, bool) {
        #[cfg(target_arch = "x86")]
        return (PIT, 65536, false);
        #[cfg(target_arch = "aarch64")]
        return (clock::domain().unwrap().hz(), i32::MAX as u32, true);
    }
}

#[cfg(target_arch = "x86")]
pub(crate) const CELL: u8 = 4;
#[cfg(target_arch = "aarch64")]
pub(crate) const CELL: u8 = 5;
static mut T: Timer<1> = Timer::new(CELL);
static mut OVERDUE: Option<u64> = None;
pub fn start() {
    let Some(e) = clock::domain() else { return };
    let next = clock::now().unwrap().0 + PERIOD;
    // SAFETY: single CPU boot before first interrupt.
    unsafe {
        arm(&mut *(&raw mut T), e, next);
    }
}

fn arm(t: &mut Timer<1>, e: &clock::Epoch, next: u64) {
    t.batch(
        e,
        &mut Hardware,
        |_, _| {},
        |b| b.set(0, 0, Some(When::At(next))),
    )
    .unwrap();
    if t.armed.is_none() {
        // Commit crossed expiry. Keep the original phase for the retry.
        // SAFETY: boot or non-nested local IRQ owns this pending phase.
        unsafe {
            OVERDUE = Some(next);
        }
        platform::program(Write::Relative(32));
    }
}

pub fn irq() -> Option<u32> {
    #[cfg(feature = "timer-test")]
    if crate::timer_test::capture() {
        return None;
    }
    let Some(e) = clock::domain() else {
        return Some(time::tick() as u32);
    };
    // SAFETY: non-nested local IRQ, no timer reference held across a switch.
    let t = unsafe { &mut *(&raw mut T) };
    // SAFETY: the pending phase has the same exclusive owner as T.
    let mut due = unsafe { (&mut *(&raw mut OVERDUE)).take() }
        .map(|next| phase(next, clock::now().unwrap().0));
    if due.is_none() {
        t.interrupt(e, &mut Hardware, |a, now| due = Some(phase(a.ns, now)));
    }
    let (next, n) = due?;
    assert!(n <= time::MAX_SLEEP as u64);
    arm(t, e, next);
    Some(time::advance(n))
}
