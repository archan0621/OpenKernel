//! Mode 5 only. No console formatting or allocation in the measured region.
use crate::{
    clock::{self, Epoch, experiment::*},
    platform, time,
};
use core::{
    fmt::{self, Write},
    hint::black_box,
    time::Duration,
};

struct Serial;
impl Write for Serial {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        for b in s.bytes() {
            platform::serial(b);
        }
        Ok(())
    }
}

#[derive(Clone, Copy)]
enum Job {
    Empty,
    Raw,
    Stamp,
    Setup,
    Poll(usize),
    Replay(usize),
    Live,
    Shared,
    Separate,
}
use Job::*;

const TOTAL: usize = 4096;
#[inline(never)]
fn batch<const P: u8>(e: &Epoch, samples: &[u64; 64], job: Job) -> (u64, u64, u64, u64) {
    let at = |raw| e.sample(raw).unwrap();
    let start = at(samples[0]);
    let delay = Duration::from_nanos(at(samples[32]).ns().0 - start.ns().0);
    let ready = start.after::<P>(delay).unwrap();
    let future = Duration::from_secs(3600);
    let later = start.after::<P>(future).unwrap();
    let mut sum = 0u64;
    let mut fixes = 0u64;
    let irq = time::ticks();
    let before = platform::counter();
    match job {
        Empty | Raw | Stamp | Setup => {
            for i in 0..TOTAL {
                let raw = black_box(samples[i % 64]);
                let value = match job {
                    Empty => raw,
                    Raw => platform::counter(),
                    Stamp => at(raw).timestamp::<P>().0,
                    Setup => u64::from(black_box(at(raw).after::<P>(black_box(delay))).is_some()),
                    _ => unreachable!(),
                };
                sum = sum.wrapping_add(black_box(value));
            }
        }
        Poll(k) | Replay(k) => {
            for j in 0..TOTAL / k {
                let new;
                let deadline = if matches!(job, Replay(_)) {
                    new = black_box(start).after::<P>(black_box(delay)).unwrap();
                    &new
                } else {
                    black_box(&ready)
                };
                for i in 0..k {
                    let (due, fix) = deadline
                        .check(at(black_box(samples[(j * k + i) % 64])))
                        .unwrap();
                    sum += u64::from(black_box(due));
                    fixes += u64::from(fix);
                }
            }
        }
        Live => {
            for _ in 0..TOTAL {
                let d = at(platform::counter())
                    .after::<P>(black_box(future))
                    .unwrap();
                let (due, fix) = d.check(at(platform::counter())).unwrap();
                sum += u64::from(black_box(!due));
                fixes += u64::from(fix);
            }
        }
        Shared | Separate => {
            for _ in 0..TOTAL / 8 {
                let common = if matches!(job, Shared) {
                    platform::counter()
                } else {
                    0
                };
                for i in 0..8 {
                    let now = if matches!(job, Shared) {
                        common
                    } else {
                        platform::counter()
                    };
                    let d = black_box(if i % 2 == 0 { &ready } else { &later });
                    let (due, fix) = d.check(at(now)).unwrap();
                    sum += u64::from(black_box(due));
                    fixes += u64::from(fix);
                }
            }
        }
    }
    black_box((sum, fixes));
    let elapsed = platform::counter().wrapping_sub(before) & (u64::MAX >> (64 - e.bits()));
    (elapsed, time::ticks() - irq, sum, fixes)
}

pub fn run() -> ! {
    clock::probe();
    let e = clock::domain().unwrap();
    platform::cpu_idle();
    assert!(!platform::irq_masked());
    let samples = core::array::from_fn(|_| platform::counter());
    for (id, job) in [
        Empty,
        Raw,
        Stamp,
        Setup,
        Poll(1),
        Poll(8),
        Poll(64),
        Poll(1024),
        Replay(1),
        Replay(8),
        Replay(64),
        Replay(1024),
        Live,
        Shared,
        Separate,
    ]
    .into_iter()
    .enumerate()
    {
        let n = if id < 2 { 1 } else { 3 };
        for round in 0..=30 {
            for slot in 0..n {
                let path = (slot + round + id) % n;
                let (dt, irq, sum, fixes) = match path {
                    0 => batch::<A>(e, &samples, job),
                    1 => batch::<B>(e, &samples, job),
                    _ => batch::<C>(e, &samples, job),
                };
                if round > 0 {
                    writeln!(
                        Serial,
                        "BENCH {id} {round} {path} {TOTAL} {dt} {irq} {sum} {fixes}"
                    )
                    .unwrap();
                }
            }
        }
    }
    writeln!(Serial, "BENCH DONE").unwrap();
    loop {
        platform::halt();
    }
}
