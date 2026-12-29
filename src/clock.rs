//! Single boot epoch. No resynchronization, suspend or source changes.
#[cfg(any(test, feature = "clock-compare"))]
use core::time::Duration;
const N: u128 = 1_000_000_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct MonotonicNs(pub u64);
#[derive(Clone, Copy)]
pub struct CounterDelta(u64);
#[derive(Clone, Copy)]
pub struct CounterInstant<'a> {
    epoch: &'a Epoch,
    delta: CounterDelta,
}

pub struct Epoch {
    hz: u64,
    origin: u64,
    bits: u32,
    mask: u64,
    limit: u64,
    mult: u128,
    #[cfg(any(test, feature = "clock-d"))]
    factor: Option<core::num::NonZeroU32>,
}

impl Epoch {
    pub fn new(hz: u64, origin: u64, bits: u32) -> Option<Self> {
        if hz == 0 || hz > u32::MAX as u64 || !(2..=64).contains(&bits) {
            return None;
        }
        let mask = u64::MAX >> (64 - bits);
        let limit = ((mask / 2) as u128).min(u128::from(u64::MAX) * u128::from(hz) / N) as u64;
        Some(Self {
            hz,
            origin: origin & mask,
            bits,
            mask,
            limit,
            mult: (N << 64) / u128::from(hz),
            #[cfg(any(test, feature = "clock-d"))]
            factor: if N as u64 % hz == 0 {
                core::num::NonZeroU32::new((N as u64 / hz) as u32)
            } else {
                None
            },
        })
    }
    pub fn hz(&self) -> u64 {
        self.hz
    }
    pub fn origin(&self) -> u64 {
        self.origin
    }
    pub fn bits(&self) -> u32 {
        self.bits
    }
    pub fn limit(&self) -> u64 {
        self.limit
    }
    pub fn sample(&self, raw: u64) -> Option<CounterInstant<'_>> {
        let d = raw.wrapping_sub(self.origin) & self.mask;
        (d <= self.limit).then_some(CounterInstant {
            epoch: self,
            delta: CounterDelta(d),
        })
    }
    pub fn max_ns(&self) -> u64 {
        self.exact(CounterDelta(self.limit)).0
    }
    fn exact(&self, d: CounterDelta) -> MonotonicNs {
        // limit bounds the quotient; the product uses at most 94 bits.
        MonotonicNs((u128::from(d.0) * N / u128::from(self.hz)) as u64)
    }
}
impl CounterInstant<'_> {
    fn approx(self) -> u64 {
        // The epoch limit keeps the Q64 product below 2^128.
        ((self.epoch.mult * u128::from(self.delta.0)) >> 64) as u64
    }
    pub fn ns(self) -> MonotonicNs {
        #[cfg(any(test, feature = "clock-d"))]
        if let Some(k) = self.epoch.factor {
            // d <= floor(u64::MAX * F / N), and k = N/F exactly.
            return MonotonicNs(self.delta.0 * u64::from(k.get()));
        }
        self.corrected()
    }
    fn corrected(self) -> MonotonicNs {
        // Truncation loses < 1/2 ns before flooring. Test the next
        // integer by cross multiplication to return the exact floor.
        let lo = self.approx();
        let adjust =
            (u128::from(lo) + 1) * u128::from(self.epoch.hz) <= u128::from(self.delta.0) * N;
        MonotonicNs(lo + u64::from(adjust))
    }
}

#[cfg(any(test, feature = "clock-compare"))]
pub mod experiment {
    use super::*;
    #[cfg(test)]
    impl Epoch {
        pub fn factor(&self) -> Option<u32> {
            self.factor.map(|k| k.get())
        }
    }
    pub const A: u8 = 0;
    pub const B: u8 = 1;
    pub const C: u8 = 2;
    pub struct Deadline<'a, const PATH: u8> {
        start: CounterInstant<'a>,
        threshold: u64,
    }
    impl<'a> CounterInstant<'a> {
        pub fn uncorrected(self) -> u64 {
            self.approx()
        }
        pub fn timestamp<const PATH: u8>(self) -> MonotonicNs {
            if PATH == B {
                self.corrected()
            } else {
                self.epoch.exact(self.delta)
            }
        }
        pub fn after<const PATH: u8>(self, delay: Duration) -> Option<Deadline<'a, PATH>> {
            let ns = u64::try_from(delay.as_nanos()).ok()?;
            let available = self.epoch.limit - self.delta.0;
            let product = u128::from(ns) * u128::from(self.epoch.hz);
            if product > u128::from(available) * N {
                return None;
            }
            let threshold = if PATH == C {
                self.delta.0 + product.div_ceil(N) as u64
            } else {
                ns
            };
            Some(Deadline {
                start: self,
                threshold,
            })
        }
    }
    impl Epoch {
        pub fn absolute<const PATH: u8>(&self, ns: MonotonicNs) -> Option<Deadline<'_, PATH>> {
            self.sample(self.origin)?.after(Duration::from_nanos(ns.0))
        }
    }
    impl<const PATH: u8> Deadline<'_, PATH> {
        pub fn check(&self, now: CounterInstant<'_>) -> Option<(bool, bool)> {
            if !core::ptr::eq(now.epoch, self.start.epoch) {
                return None;
            }
            if PATH == C {
                return Some((now.delta.0 >= self.threshold, false));
            }
            let Some(d) = now.delta.0.checked_sub(self.start.delta.0) else {
                return Some((false, false));
            };
            let elapsed = CounterInstant {
                epoch: now.epoch,
                delta: CounterDelta(d),
            };
            if PATH == B {
                let lo = elapsed.approx();
                if lo >= self.threshold {
                    return Some((true, false));
                }
                if self.threshold - lo > 1 {
                    return Some((false, false));
                }
            }
            Some((elapsed.timestamp::<A>().0 >= self.threshold, PATH == B))
        }
    }
}

#[cfg(not(test))]
mod runtime {
    use super::*;
    use crate::{console::Output, platform, time};
    use core::fmt::Write;
    static mut DOMAIN: Option<Epoch> = None;

    pub fn domain() -> Option<&'static Epoch> {
        // SAFETY: installed before consumers and immutable until shutdown.
        unsafe { (*(&raw const DOMAIN)).as_ref() }
    }
    pub(crate) fn init() {
        assert!(domain().is_none());
        let Some((hz, bits)) = platform::clock_init() else {
            crate::console::write("CLOCK unavailable; IRQ control only\n");
            return;
        };
        let epoch = Epoch::new(hz, platform::counter(), bits).expect("clock config");
        // SAFETY: single boot CPU, no readers or IRQs until publication.
        unsafe {
            (&raw mut DOMAIN).write(Some(epoch));
        }
    }
    pub fn now() -> Option<MonotonicNs> {
        Some(domain()?.sample(platform::counter())?.ns())
    }
    pub fn probe() {
        let e = domain().expect("hardware clock required");
        let masked = platform::irq_masked();
        let (delta, events) = platform::critical(|| {
            let count = time::ticks();
            let start = now().unwrap();
            let mut last = start;
            for _ in 0..4096 {
                let next = now().unwrap();
                assert!(next >= last);
                last = next;
                if last.0 - start.0 >= 1000 {
                    break;
                }
            }
            (last.0 - start.0, time::ticks() - count)
        });
        assert_eq!(masked, platform::irq_masked());
        assert!(delta > 0 && events == 0);
        let _ = writeln!(
            Output,
            "CLOCK source={} hz={} bits={} origin={} max_ns={} masked_ns={delta} irq_delta={events}",
            platform::CLOCK_NAME,
            e.hz,
            e.bits,
            e.origin,
            e.max_ns()
        );
    }
}
#[cfg(not(test))]
pub use runtime::*;
