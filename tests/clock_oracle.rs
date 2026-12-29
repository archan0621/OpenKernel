#[path = "../src/clock.rs"]
pub mod clock;
use clock::{Epoch, MonotonicNs, experiment::*};
use std::{
    io::{self, BufRead},
    time::Duration,
};

fn verify<const P: u8>(e: &Epoch, c: &[u64]) -> u64 {
    let [sample, expected, start, ns, absolute, relative]: [u64; 6] = c.try_into().unwrap();
    let at = |d| e.sample(e.origin().wrapping_add(d)).unwrap();
    assert_eq!(at(sample).timestamp::<P>().0, expected);
    assert_eq!(at(sample).ns().0, expected);
    let mut corrections = 0;
    for (target, first) in [
        (e.absolute::<P>(MonotonicNs(ns)), absolute),
        (at(start).after::<P>(Duration::from_nanos(ns)), relative),
    ] {
        if first > e.limit() {
            assert!(target.is_none());
            continue;
        }
        let deadline = target.unwrap();
        for d in [first.saturating_sub(1), first, first + 1, sample] {
            if d <= e.limit() {
                let (due, fix) = deadline.check(at(d)).unwrap();
                assert_eq!(due, d >= first, "path={P} at={d} first={first}");
                corrections += u64::from(fix);
            }
        }
    }
    corrections
}

fn main() {
    let args: Vec<_> = std::env::args().collect();
    let hz = args[1].parse().unwrap();
    let bits = args[2].parse().unwrap();
    let e = Epoch::new(hz, u64::MAX - 7, bits).unwrap();
    assert_eq!(e.factor(), args[4].parse::<u32>().ok().filter(|k| *k != 0));
    for width in [0, 1, 65, u32::MAX] {
        assert!(Epoch::new(hz, 0, width).is_none());
    }
    assert!(Epoch::new(1 << 32, 0, bits).is_none());
    assert!(Epoch::new(0, 0, bits).is_none());
    assert!(Epoch::new(u64::MAX, 0, bits).is_none());
    let origin = e.sample(e.origin()).unwrap();
    assert!(origin.after::<C>(Duration::MAX).is_none());
    assert!(e.sample(e.origin().wrapping_add(1 << (bits - 1))).is_none());
    assert!(e.sample(e.origin().wrapping_add(e.limit() + 1)).is_none());
    let other = Epoch::new(hz, 0, bits).unwrap();
    assert!(
        origin
            .after::<C>(Duration::ZERO)
            .unwrap()
            .check(other.sample(0).unwrap())
            .is_none()
    );
    let mut previous = 0;
    let mut max_error = 0;
    let mut corrections = 0;
    for (i, line) in io::stdin().lock().lines().enumerate() {
        let line = line.unwrap();
        let c: Vec<u64> = line
            .split_whitespace()
            .map(|s| s.parse().unwrap())
            .collect();
        let result = std::panic::catch_unwind(|| {
            assert!(c[1] >= previous);
            verify::<A>(&e, &c);
            verify::<C>(&e, &c);
            verify::<B>(&e, &c)
        })
        .unwrap_or_else(|_| panic!("seed={} hz={hz} case={i} operands={line}", args[3]));
        previous = c[1];
        corrections += result;
        let approx = e
            .sample(e.origin().wrapping_add(c[0]))
            .unwrap()
            .uncorrected();
        max_error = max_error.max(previous - approx);
        assert!(max_error <= 1);
    }
    println!("{max_error} {corrections}");
}
