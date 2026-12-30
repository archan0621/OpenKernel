#[path = "../src/clock.rs"]
pub mod clock;
#[path = "../src/shot.rs"]
pub mod shot;
use clock::Epoch;
use shot::*;
struct Fake {
    raw: u64,
    hz: u64,
    native: bool,
    read_at: u64,
    last: Write,
}
impl Device for Fake {
    fn range(&self) -> (u64, u32, bool) {
        (
            if self.native { self.hz } else { 1193182 },
            127,
            self.native,
        )
    }
    fn read(&mut self) -> u64 {
        let r = self.raw;
        self.read_at = r;
        self.raw = r.wrapping_add(1);
        r
    }
    fn write(&mut self, w: Write) {
        let n = match w {
            Write::Relative(n) => n as u64,
            Write::Absolute(v) => v.wrapping_sub(self.raw.wrapping_sub(1)),
            Write::Off => 0,
        };
        assert!(n <= 127);
        self.last = w;
        self.raw = self.raw.wrapping_add(1);
    }
}
fn simulate(cell: u8, native: bool, hz: u64, width: u32, n: u32) {
    let origin = u64::MAX - 9;
    let e = Epoch::new(hz, origin, width).unwrap();
    let mut d = Fake {
        raw: origin,
        hz,
        native,
        read_at: 0,
        last: Write::Off,
    };
    let mut t = Timer::<4>::new(cell);
    let mut slots = [None; 4];
    let mut seed = 73100u32;
    let mut effective_count = 0;
    let ns = |raw: u64| (raw.wrapping_sub(origin) as u128 * 1_000_000_000 / hz as u128) as u64;
    for i in 0..=n {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        let slot = (seed >> 29) as usize % 4;
        let delay = u64::from(seed % 20000);
        let mut events = vec![];
        let mut take = |a: Alarm, now: u64| events.push((a.ns, a.id, now));
        let before = d.raw;
        if i == n || seed % 7 == 0 {
            d.raw = d
                .raw
                .wrapping_add(if i == n { 10000 } else { u64::from(seed % 101) });
            t.interrupt(&e, &mut d, &mut take);
        } else {
            let when = match seed % 6 {
                0 => None,
                1 => Some(When::At(0)),
                2 => Some(When::At(10000)),
                _ => Some(When::After(delay)),
            };
            let effective = when.is_some() || slots[slot].is_some();
            slots[slot] = when.map(|w| {
                (
                    match w {
                        When::At(x) => x,
                        When::After(x) => ns(before) + x,
                    },
                    i,
                )
            });
            t.batch(&e, &mut d, &mut take, |b| b.set(slot, i, when))
                .unwrap();
            if !effective {
                continue;
            }
            effective_count += 1;
        }
        let now = ns(d.read_at);
        let mut want = vec![];
        for s in &mut slots {
            if let Some((at, id)) = *s {
                if at <= now {
                    want.push((at, id, now));
                    *s = None
                }
            }
        }
        want.sort();
        assert_eq!(events, want, "cell {cell} model {native} seed {seed} i {i}");
        let first = slots.iter().flatten().min().copied();
        assert_eq!(first, t.earliest().map(|a| (a.ns, a.id)));
        assert_eq!(first.map(|p| p.0), t.armed);
        assert_eq!(first.is_none(), d.last == Write::Off);
        d.raw = d.raw.wrapping_add(2);
    }
    assert!(t.earliest().is_none());
    if n > 10000 {
        assert!(effective_count >= 100000);
        println!("Effective mutations {effective_count}");
    }
}
fn boundaries(cell: u8, native: bool) {
    let hz = if native { 62_500_000 } else { 100_000_000 };
    let e = Epoch::new(hz, 0, 64).unwrap();
    for width in [1, 2, 3, 126, 127, 128] {
        let mut d = Fake {
            hz,
            native,
            raw: 0,
            read_at: 0,
            last: Write::Off,
        };
        let mut t = Timer::<1>::new(cell);
        let rate = if native { hz } else { 1193182 };
        let end = width * 1_000_000_000 / rate + 1;
        let mut seen = vec![];
        t.batch(
            &e,
            &mut d,
            |a, _| seen.push(a.id),
            |b| b.set(0, 1, Some(When::At(end))),
        )
        .unwrap();
        if !seen.is_empty() {
            assert!(end <= d.read_at * 1_000_000_000 / hz);
            continue;
        }
        let eligible = (end * hz + 999_999_999) / 1_000_000_000;
        d.raw = eligible - 1;
        t.interrupt(&e, &mut d, |_, _| panic!("early"));
        d.raw = eligible;
        t.batch(
            &e,
            &mut d,
            |_, _| panic!("cancel lost"),
            |b| b.set(0, 2, None),
        )
        .unwrap();
        t.interrupt(&e, &mut d, |_, _| panic!("stale"));
        assert_eq!(d.last, Write::Off);
        t.batch(
            &e,
            &mut d,
            |_, _| panic!(),
            |b| {
                b.set(0, 3, Some(When::At(e.max_ns())))?;
                b.set(0, 4, Some(When::After(u64::MAX)))
            },
        )
        .unwrap_err();
        assert_eq!(t.earliest().unwrap().id, 3);
        assert_eq!(t.armed, Some(e.max_ns()));
        assert_ne!(d.last, Write::Off);
    }
}
fn main() {
    // The same independent predicates must reject deliberately wrong fixtures.
    let valid = |rate: u128, delay: u128, ticks: u128| {
        ticks * 1_000_000_000 >= rate * delay
            && (ticks == 0 || (ticks - 1) * 1_000_000_000 < rate * delay)
    };
    assert!(!valid(24_000_000, 42, 1));
    for rate in [1_193_182, 24_000_000, 62_500_000, 100_000_000] {
        for delay in [0, 1, 15, 16, 17, 41, 42, 999_999_999, u64::MAX - 1] {
            assert!(valid(
                rate as u128,
                delay as u128,
                ceil(delay, rate, NS) as u128
            ));
        }
    }
    for native in [false, true] {
        for cell in 0..9 {
            boundaries(cell, native);
            simulate(
                cell,
                native,
                if native { 62500000 } else { 100000000 },
                if native { 56 } else { 64 },
                150000,
            );
            simulate(cell, native, 24000000, 24, 1000);
            simulate(cell, native, 123456789, 32, 1000);
            println!("MODEL {native} {cell} OK");
        }
    }
    assert_eq!(phase(10000000, 125000000), (130000000, 12));
    let mut naive = 0;
    let mut locked = PERIOD;
    for _ in 0..1000 {
        naive += PERIOD + 50_000;
        locked = phase(locked, locked + 50_000).0;
    }
    println!(
        "Injected handler delay 50000 ns x1000: naive drift {} ns locked {} ns",
        naive - 1000 * PERIOD,
        locked - 1001 * PERIOD
    );
}
