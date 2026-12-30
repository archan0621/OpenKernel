//! Single-owner alarms. The caller excludes IRQs for the whole transaction.
use crate::clock::Epoch;
pub const NS: u64 = 1_000_000_000;
pub const PIT: u64 = 1_193_182;
pub const PERIOD: u64 = 10_000_000;
pub fn ceil(x: u64, m: u64, d: u64) -> u64 {
    (u128::from(x) * u128::from(m))
        .div_ceil(u128::from(d))
        .try_into()
        .unwrap()
}
#[derive(Clone, Copy)]
pub enum When {
    After(u64),
    At(u64),
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Write {
    Off,
    Relative(u32),
    Absolute(u64),
}
pub trait Device {
    fn read(&mut self) -> u64;
    fn write(&mut self, w: Write);
    fn range(&self) -> (u64, u32, bool);
}
#[derive(Clone, Copy, Debug)]
pub struct Alarm {
    pub id: u32,
    pub ns: u64,
    base: u64,
    value: u64,
}
pub struct Timer<const N: usize> {
    slots: [Option<Alarm>; N],
    pub armed: Option<u64>,
    pub checkpoint: Option<u64>,
    #[cfg(any(test, feature = "timer-test"))]
    row: u8,
    #[cfg(any(test, feature = "timer-test"))]
    col: u8,
    dirty: bool,
}
impl<const N: usize> Timer<N> {
    fn policy(&self) -> (u8, u8) {
        #[cfg(any(test, feature = "timer-test"))]
        return (self.row, self.col);
        #[cfg(not(any(test, feature = "timer-test")))]
        return (crate::timer::CELL / 3, crate::timer::CELL % 3);
    }
    pub const fn new(cell: u8) -> Self {
        assert!(cell < 9);
        #[cfg(not(any(test, feature = "timer-test")))]
        assert!(cell == crate::timer::CELL);
        Self {
            slots: [None; N],
            armed: None,
            checkpoint: None,
            #[cfg(any(test, feature = "timer-test"))]
            row: cell / 3,
            #[cfg(any(test, feature = "timer-test"))]
            col: cell % 3,
            dirty: false,
        }
    }
    pub fn earliest(&self) -> Option<Alarm> {
        self.slots
            .iter()
            .flatten()
            .min_by_key(|a| (a.ns, a.id))
            .copied()
    }
    pub fn batch<D: Device, R>(
        &mut self,
        e: &Epoch,
        d: &mut D,
        mut deliver: impl FnMut(Alarm, u64),
        f: impl FnOnce(&mut Batch<'_, N, D>) -> R,
    ) -> R {
        let mut b = Batch {
            timer: self,
            e,
            d,
            left: 32,
        };
        let r = f(&mut b);
        b.timer.commit(e, b.d, &mut deliver);
        r
    }
    pub fn interrupt(&mut self, e: &Epoch, d: &mut impl Device, deliver: impl FnMut(Alarm, u64)) {
        if self.earliest().is_none() {
            d.write(Write::Off);
            return;
        }
        self.checkpoint = Some(0);
        self.dirty = true;
        self.commit(e, d, deliver);
    }
    fn commit(&mut self, e: &Epoch, d: &mut impl Device, mut deliver: impl FnMut(Alarm, u64)) {
        if !self.dirty {
            return;
        }
        self.dirty = false;
        let raw = d.read();
        let t = e.sample(raw).expect("expired epoch");
        let now = t.ns().0;
        let count = raw.wrapping_sub(e.origin()) & (u64::MAX >> (64 - e.bits()));
        while let Some(a) = self.earliest() {
            if if self.policy().0 == 2 {
                a.value > count
            } else {
                a.ns > now
            } {
                break;
            }
            let slot = self
                .slots
                .iter_mut()
                .find(|x| x.is_some_and(|x| (x.ns, x.id) == (a.ns, a.id)))
                .unwrap();
            *slot = None;
            deliver(a, now);
        }
        if self.policy().1 != 0
            || self.armed != self.earliest().map(|a| a.ns)
            || self.checkpoint == Some(0)
        {
            self.program(e, d, raw, now, count);
        }
    }
    fn program(&mut self, e: &Epoch, d: &mut impl Device, raw: u64, now: u64, count: u64) {
        let next = self.earliest();
        let key = next.map(|a| a.ns);
        if self.policy().1 != 0 && self.armed == key && self.checkpoint.is_none_or(|c| count < c) {
            return;
        }
        self.armed = key;
        let Some(a) = next else {
            self.checkpoint = None;
            d.write(Write::Off);
            return;
        };
        let (hz, max, native) = d.range();
        let distance = match self.policy().0 {
            0 => ceil(a.value.saturating_sub(now.saturating_sub(a.base)), hz, NS),
            1 => ceil(a.ns.saturating_sub(now), hz, NS),
            _ => {
                let diff = a.value.saturating_sub(count);
                if native { diff } else { ceil(diff, hz, e.hz()) }
            }
        };
        let n = distance.clamp(if native { 1 } else { 2 }, u64::from(max));
        self.checkpoint = Some(count + ceil(n, e.hz(), hz));
        if native && self.policy().0 == 2 {
            // Preserve all physical high bits, even for a masked epoch origin.
            d.write(Write::Absolute(raw.wrapping_add(n)));
        } else {
            d.write(Write::Relative(n as u32))
        }
    }
}
pub struct Batch<'a, const N: usize, D> {
    timer: &'a mut Timer<N>,
    e: &'a Epoch,
    d: &'a mut D,
    left: u8,
}
impl<const N: usize, D: Device> Batch<'_, N, D> {
    pub fn set(&mut self, slot: usize, id: u32, when: Option<When>) -> Result<(), ()> {
        if self.left == 0 || slot >= N {
            return Err(());
        }
        let e = self.e;
        let t = &mut self.timer;
        let raw = self.d.read();
        let now = e.sample(raw).ok_or(())?.ns().0;
        let item = if let Some(w) = when {
            let ns = match w {
                When::At(n) => n,
                When::After(n) => now.checked_add(n).ok_or(())?,
            };
            if ns > e.max_ns() {
                return Err(());
            }
            let base = now.min(ns);
            Some(Alarm {
                id,
                ns,
                base,
                value: match t.policy().0 {
                    0 => ns - base,
                    1 => ns,
                    _ => ceil(ns, e.hz(), NS),
                },
            })
        } else {
            None
        };
        self.left -= 1;
        if item.is_none() && t.slots[slot].is_none() {
            return Ok(());
        }
        t.slots[slot] = item;
        t.dirty = true;
        if t.policy().1 != 2 {
            let count = raw.wrapping_sub(e.origin()) & (u64::MAX >> (64 - e.bits()));
            t.program(e, self.d, raw, now, count);
        }
        Ok(())
    }
}
pub fn phase(next: u64, now: u64) -> (u64, u64) {
    let elapsed = (now - next) / PERIOD + 1;
    (
        next.checked_add(elapsed.checked_mul(PERIOD).unwrap())
            .expect("phase horizon"),
        elapsed,
    )
}
