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
}
fn main() {
    for native in [false, true] {
        for cell in 0..9 {
            simulate(
                cell,
                native,
                if native { 62500000 } else { 100000000 },
                if native { 56 } else { 64 },
                120000,
            );
            simulate(cell, native, 24000000, 24, 1000);
            simulate(cell, native, 123456789, 32, 1000);
            println!("MODEL {native} {cell} OK");
        }
    }
    assert_eq!(phase(10000000, 125000000), (130000000, 12));
}
