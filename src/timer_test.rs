use crate::{clock, platform, shot::*, time, timer::Hardware};
use core::fmt::{self, Write as Fmt};
struct Serial;
impl Fmt for Serial {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        for b in s.bytes() {
            platform::serial(b)
        }
        Ok(())
    }
}
macro_rules! log {($($arg:tt)*)=>{writeln!(Serial,$($arg)*).unwrap()}}
#[derive(Default)]
struct Meter {
    reads: u64,
    writes: u64,
    programs: u64,
    narrow: bool,
}
impl Device for Meter {
    fn read(&mut self) -> u64 {
        if cfg!(feature = "timer-stats") {
            self.reads += 1
        }
        platform::counter()
    }
    fn write(&mut self, w: Write) {
        if cfg!(feature = "timer-stats") {
            self.programs += 1;
            self.writes += if w == Write::Off {
                1
            } else if cfg!(target_arch = "x86") {
                3
            } else {
                2
            };
        }
        platform::program(w)
    }
    fn range(&self) -> (u64, u32, bool) {
        let (hz, max, n) = Hardware.range();
        (hz, if self.narrow { (hz / 2000) as u32 } else { max }, n)
    }
}
struct Probe {
    t: Timer<8>,
    d: Meter,
    irq: u64,
    early: u64,
    events: u64,
    entry: u64,
    dispatch: u64,
    active: u64,
    expect: u32,
}
impl Probe {
    fn new(cell: u8) -> Self {
        Self {
            t: Timer::new(cell),
            d: Meter::default(),
            irq: 0,
            early: 0,
            events: 0,
            entry: 0,
            dispatch: 0,
            active: 0,
            expect: 0,
        }
    }
    fn set(&mut self, id: u32, w: Option<When>) {
        let e = clock::domain().unwrap();
        self.t
            .batch(
                e,
                &mut self.d,
                |a, now| {
                    assert_eq!(a.id, id);
                    assert!(now >= a.ns);
                    self.events += 1;
                    self.entry = now;
                    self.dispatch = now;
                },
                |b| b.set(0, id, w),
            )
            .unwrap();
        self.expect = id;
    }
}
static mut STATE: Option<Probe> = None;
fn with<R>(f: impl FnOnce(&mut Probe) -> R) -> R {
    assert!(platform::irq_masked());
    // SAFETY: one CPU, local IRQs masked. No callback enables IRQ or blocks.
    unsafe { f((*(&raw mut STATE)).as_mut().unwrap()) }
}
fn reset(cell: u8) {
    assert!(platform::irq_masked());
    platform::program(Write::Off);
    // SAFETY: exclusive boot harness, no outstanding borrows.
    unsafe { STATE = Some(Probe::new(cell)) }
}
pub fn capture() -> bool {
    let entry = platform::counter();
    // SAFETY: non-nested IRQ; only probe boots install state.
    if unsafe { (*(&raw const STATE)).is_none() } {
        return false;
    }
    with(|p| {
        let e = clock::domain().unwrap();
        p.irq += 1;
        let before = p.events;
        p.t.interrupt(e, &mut p.d, |a, now| {
            assert!(now >= a.ns && p.expect == a.id);
            p.entry = e.sample(entry).unwrap().ns().0;
            p.dispatch = clock::now().unwrap().0;
            p.events += 1;
        });
        if before == p.events {
            p.early += 1
        }
        p.active += platform::counter().wrapping_sub(entry);
    });
    true
}
fn now() -> u64 {
    clock::now().unwrap().0
}
fn wait(before: u64) {
    for _ in 0..256 {
        if with(|p| p.events) > before {
            assert_eq!(with(|p| p.events), before + 1);
            return;
        }
        platform::probe_idle();
    }
    panic!()
}
fn check(cell: u8) {
    reset(cell);
    let e = clock::domain().unwrap();
    with(|p| {
        let future = now() + PERIOD;
        p.set(1, Some(When::At(future)));
        p.set(2, Some(When::At(future + PERIOD)));
        p.set(3, Some(When::At(future)));
        assert!(
            p.t.batch(
                e,
                &mut p.d,
                |_, _| panic!(),
                |b| b.set(0, 5, Some(When::After(u64::MAX)))
            )
            .is_err()
        );
        assert_eq!(p.t.earliest().unwrap().id, 3);
        p.set(4, None);
        p.set(5, Some(When::At(0)));
        p.set(6, Some(When::After(0)));
        assert_eq!(p.events, 2);
        p.d.narrow = true;
        p.t.batch(
            e,
            &mut p.d,
            |_, _| panic!(),
            |b| {
                b.set(0, 7, Some(When::After(10_000_000))).unwrap();
                platform::critical(|| b.set(0, 8, Some(When::After(4_000_000)))).unwrap();
            },
        );
        p.expect = 8;
    });
    wait(2);
    let retries = with(|p| p.early);
    with(|p| {
        p.d.narrow = false;
        p.set(9, Some(When::After(1)));
    });
    let start = now();
    for _ in 0..2_000_000 {
        if now() - start >= 32_000_000 {
            break;
        }
    }
    assert!(now() - start >= 32_000_000);
    let n = with(|p| {
        let before = p.events;
        p.set(10, Some(When::After(1_000_000)));
        before
    });
    wait(n);
    log!("CHECK {} {} {}", cell, retries, with(|p| p.irq));
}
fn next(s: &mut u32) -> u32 {
    *s = s.wrapping_mul(1664525).wrapping_add(1013904223);
    *s
}
fn replay(cell: u8, kind: u32, k: usize, relative: bool, mut seed: u32, n: usize) {
    reset(cell);
    let e = clock::domain().unwrap();
    let mut trace = [0u32; 10000];
    for v in &mut trace[..n] {
        *v = next(&mut seed)
    }
    let mut active = 0;
    let mut off = 0;
    let base = now() + 30 * NS;
    for i in (0..n).step_by(k) {
        platform::probe_window();
        let before = platform::counter();
        with(|p| {
            p.t.batch(
                e,
                &mut p.d,
                |_, _| panic!(),
                |b| {
                    for j in i..(i + k).min(n) {
                        let r = trace[j];
                        let slot = if kind < 2 { j % 8 } else { r as usize % 8 };
                        let x = match kind {
                            0 => j,
                            1 => n - j,
                            _ => (r >> 8) as usize % 16,
                        } as u64
                            * 100000;
                        let w = if kind >= 2 && r >> 30 == 0 {
                            None
                        } else if relative {
                            Some(When::After(30 * NS + x))
                        } else {
                            Some(When::At(base + x))
                        };
                        b.set(slot, j as u32, w).unwrap();
                    }
                },
            )
        });
        let elapsed = platform::counter().wrapping_sub(before);
        active += elapsed;
        off = off.max(elapsed);
    }
    with(|p| {
        p.t.batch(
            e,
            &mut p.d,
            |_, _| panic!(),
            |b| {
                for j in 0..8 {
                    b.set(j, 0, None).unwrap()
                }
            },
        );
        assert!(p.t.earliest().is_none());
        log!(
            "TRACE {} {} {} {} {} {} {} {} {} {} {}",
            cell,
            kind,
            k,
            relative as u8,
            n,
            active,
            off,
            p.d.reads,
            p.d.programs,
            p.d.writes,
            p.irq
        );
    });
}
fn live(cell: u8, periodic: bool, n: usize) {
    reset(cell);
    let mut active = 0;
    let mut off = 0;
    let mut samples = [(0u64, 0u64, 0u64); 128];
    let start = now();
    for (i, s) in samples[..n].iter_mut().enumerate() {
        platform::probe_window();
        let before = platform::counter();
        let target = if periodic {
            start + (i + 1) as u64 * PERIOD
        } else {
            now() + 400_000
        };
        with(|p| {
            if !periodic {
                p.set(1, Some(When::After(PERIOD)));
                p.set(2, Some(When::At(target + PERIOD)));
                p.set(3, None);
            }
            p.set(4, Some(When::At(target)));
        });
        let dt = platform::counter().wrapping_sub(before);
        active += dt;
        off = off.max(dt);
        wait(i as u64);
        *s = with(|p| {
            assert!(p.dispatch >= target);
            (target, p.entry, p.dispatch)
        });
    }
    with(|p| {
        log!(
            "LIVE {} {} {} {} {} {} {} {} {} {} {}",
            cell,
            periodic as u8,
            n,
            active,
            p.active,
            off,
            p.irq,
            p.early,
            p.d.reads,
            p.d.programs,
            p.d.writes
        )
    });
    for (target, entry, dispatch) in &samples[..n] {
        log!("L {} {} {}", target, entry, dispatch);
    }
}
pub fn run(mode: u32) -> ! {
    let ticks = time::ticks();
    let e = clock::domain().unwrap();
    let mut seed = mode;
    let mut order = [0, 1, 2, 3, 4, 5, 6, 7, 8, 4];
    for i in (1..10).rev() {
        let j = next(&mut seed) as usize % (i + 1);
        order.swap(i, j);
    }
    let before = platform::counter();
    for _ in 0..256 {
        core::hint::black_box(platform::counter());
    }
    let cost = platform::counter().wrapping_sub(before);
    log!("SHOT {} {} {}", mode, e.hz(), cost);
    let raw = platform::counter();
    for _ in 0..128 {
        platform::program(Write::Relative(60000))
    }
    let backend = platform::counter().wrapping_sub(raw);
    platform::program(Write::Off);
    log!("BACKEND {}", backend);
    let smoke = mode == 7;
    for cell in order {
        check(cell);
        for relative in [false, true] {
            for (kind, k) in [(0, 1), (1, 1), (2, 1), (3, 1), (3, 2), (3, 8), (3, 32)] {
                replay(
                    cell,
                    kind,
                    k,
                    relative,
                    mode,
                    if smoke { 64 } else { 10000 },
                );
            }
        }
        live(cell, false, if smoke { 4 } else { 100 });
        live(cell, true, if smoke { 2 } else { 10 });
        assert_eq!(ticks, time::ticks());
        log!("CELL {} OK", cell);
    }
    log!("SHOT DONE");
    loop {
        platform::halt()
    }
}
