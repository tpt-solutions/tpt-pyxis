// Copyright (c) 2026 TPT Solutions
// SPDX-License-Identifier: MIT OR Apache-2.0
//! Zero-dependency property-test runner.
//!
//! Provides a xorshift64* PRNG, shrinking for integers and floats, and a
//! `check` function that searches for a counterexample and shrinks it.

#![forbid(unsafe_code)]

use std::fmt::Debug;

/// xorshift64* pseudo-random generator. Deterministic for a given seed.
#[derive(Clone, Debug)]
pub struct Rng(u64);

impl Rng {
    /// Create a generator. A zero seed is replaced with a fixed non-zero value.
    pub fn new(seed: u64) -> Self {
        Rng(if seed == 0 {
            0x9E37_79B9_7F4A_7C15
        } else {
            seed
        })
    }

    /// Next 64 random bits.
    pub fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    /// Uniform integer in `lo..=hi`.
    pub fn range_i64(&mut self, lo: i64, hi: i64) -> i64 {
        assert!(lo <= hi, "empty range");
        let span = (hi as i128 - lo as i128 + 1) as u128;
        let v = (self.next_u64() as u128) % span;
        (lo as i128 + v as i128) as i64
    }

    /// Uniform float in `[0, 1)`.
    pub fn unit_f64(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 / (1u64 << 53) as f64
    }

    /// Uniform float in `[lo, hi)`.
    pub fn range_f64(&mut self, lo: f64, hi: f64) -> f64 {
        lo + (hi - lo) * self.unit_f64()
    }
}

/// Types that can propose simpler versions of a failing value.
pub trait Shrink: Clone {
    /// Candidate simplifications, roughly simplest first.
    fn shrink(&self) -> Vec<Self>;
}

impl Shrink for i64 {
    fn shrink(&self) -> Vec<Self> {
        let v = *self;
        if v == 0 {
            return Vec::new();
        }
        let mut out = vec![0, v / 2];
        out.push(v - v.signum());
        out.retain(|c| c.abs() < v.abs());
        out.dedup();
        out
    }
}

impl Shrink for f64 {
    fn shrink(&self) -> Vec<Self> {
        let v = *self;
        if !v.is_finite() || v == 0.0 {
            return Vec::new();
        }
        let mut out = vec![0.0, v / 2.0, v.trunc()];
        out.retain(|c| c.abs() < v.abs());
        out
    }
}

impl<A: Shrink, B: Shrink> Shrink for (A, B) {
    fn shrink(&self) -> Vec<Self> {
        let mut out = Vec::new();
        for a in self.0.shrink() {
            out.push((a, self.1.clone()));
        }
        for b in self.1.shrink() {
            out.push((self.0.clone(), b));
        }
        out
    }
}

/// A counterexample found by [`check`].
#[derive(Debug)]
pub struct Failure<T> {
    /// Seed the run started from.
    pub seed: u64,
    /// Index of the generated case that failed.
    pub case: usize,
    /// The value as first generated.
    pub original: T,
    /// The value after shrinking.
    pub shrunk: T,
}

/// Run `cases` random inputs through `prop`. On the first failure, shrink it
/// greedily and return it.
pub fn check<T, G, P>(seed: u64, cases: usize, mut gen: G, prop: P) -> Result<(), Failure<T>>
where
    T: Shrink + Debug,
    G: FnMut(&mut Rng) -> T,
    P: Fn(&T) -> bool,
{
    let mut rng = Rng::new(seed);
    for case in 0..cases {
        let value = gen(&mut rng);
        if prop(&value) {
            continue;
        }
        let original = value.clone();
        let mut current = value;
        let mut steps = 0usize;
        'outer: loop {
            for cand in current.shrink() {
                steps += 1;
                if steps > 10_000 {
                    break 'outer;
                }
                if !prop(&cand) {
                    current = cand;
                    continue 'outer;
                }
            }
            break;
        }
        return Err(Failure {
            seed,
            case,
            original,
            shrunk: current,
        });
    }
    Ok(())
}

/// Like [`check`], but panics with the shrunk counterexample on failure.
pub fn assert_check<T, G, P>(seed: u64, cases: usize, gen: G, prop: P)
where
    T: Shrink + Debug,
    G: FnMut(&mut Rng) -> T,
    P: Fn(&T) -> bool,
{
    if let Err(f) = check(seed, cases, gen, prop) {
        panic!(
            "property failed (seed {}, case {}): original {:?}, shrunk {:?}",
            f.seed, f.case, f.original, f.shrunk
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rng_is_deterministic_and_in_range() {
        let mut a = Rng::new(7);
        let mut b = Rng::new(7);
        for _ in 0..100 {
            assert_eq!(a.next_u64(), b.next_u64());
        }
        let mut r = Rng::new(1);
        for _ in 0..1000 {
            let v = r.range_i64(-5, 5);
            assert!((-5..=5).contains(&v));
            let f = r.range_f64(1.0, 2.0);
            assert!((1.0..2.0).contains(&f));
        }
    }

    #[test]
    fn passing_property_is_ok() {
        assert!(check(3, 500, |r| r.range_i64(0, 1000), |v| *v >= 0).is_ok());
    }

    #[test]
    fn failing_integer_shrinks_to_boundary() {
        let f = check(42, 1000, |r| r.range_i64(0, 1_000_000), |v| *v < 101).unwrap_err();
        assert!(f.shrunk >= 101 && f.shrunk <= 200, "shrunk to {}", f.shrunk);
        assert!(f.original >= 101);
    }

    #[test]
    fn failing_float_shrinks() {
        let f = check(9, 1000, |r| r.range_f64(-1e6, 1e6), |v| v.abs() < 10.0).unwrap_err();
        assert!(f.shrunk.abs() >= 10.0 && f.shrunk.abs() < 1e6);
    }

    #[test]
    fn tuple_shrinks_both_sides() {
        let f = check(
            5,
            1000,
            |r| (r.range_i64(0, 500), r.range_i64(0, 500)),
            |(a, b)| a + b < 100,
        )
        .unwrap_err();
        assert!(f.shrunk.0 + f.shrunk.1 >= 100);
    }
}
