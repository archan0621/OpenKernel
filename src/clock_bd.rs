//! Isolated timestamp measurements. Candidate selection is compiled into ns().
use crate::{
    clock::{self, Epoch},
    platform, time,
};
use core::{
    fmt::{self, Write},
    hint::black_box,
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

const N: usize = 4096;
// Recorded boot origins from the reference PC and virt CLOCK records.
const RAW: [u64; 8] = [6700, 159437, 4400, 271187, 9600, 233125, 5000, 4400];

#[inline(never)]
fn batch(job: usize, e: &Epoch) -> (u64, u64, u64) {
    let mut sum = 0u64;
    let mut last = 0;
    let ticks = time::ticks();
    let before = platform::counter();
    for i in 0..N {
        let v = match job {
            0 => black_box(i as u64),
            1 => platform::counter(),
            2 | 3 => e.sample(black_box(RAW[i % RAW.len()])).unwrap().ns().0,
            4 => {
                let now = clock::now().unwrap().0;
                assert!(now >= last);
                last = now;
                now
            }
            _ => unreachable!(),
        };
        sum = sum.wrapping_add(black_box(v));
    }
    black_box(sum);
    let elapsed = platform::counter().wrapping_sub(before) & (u64::MAX >> (64 - e.bits()));
    (elapsed, time::ticks() - ticks, sum)
}

pub fn run() -> ! {
    clock::probe();
    let e = clock::domain().unwrap();
    let replay = Epoch::new(e.hz(), 0, e.bits()).unwrap();
    let fallback = Epoch::new(black_box(24_000_000), 0, e.bits()).unwrap();
    platform::cpu_idle();
    assert!(!platform::irq_masked());
    for round in 0..=30 {
        for slot in 0..5 {
            let job = (slot + round) % 5;
            let epoch = black_box(if job == 3 { &fallback } else { &replay });
            let (dt, irq, sum) = batch(job, epoch);
            if round != 0 {
                writeln!(Serial, "BD {job} {round} {N} {dt} {irq} {sum}").unwrap();
            }
        }
    }
    writeln!(Serial, "BD DONE").unwrap();
    loop {
        platform::halt();
    }
}
