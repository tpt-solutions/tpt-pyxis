# pyxis-testkit

A zero-dependency property-test runner for tpt-pyxis. It provides a deterministic xorshift64\*
pseudo-random generator, shrinking for integers, floats and pairs, and a `check` function that
searches for a counterexample and reduces it to a small one.

It exists so the workspace needs no external test framework. `proptest` and `quickcheck` were
planned and then replaced, so that the test suite adds no dependencies (see
[todo.md](../../todo.md), replacements table).

> **Status:** Phase 0. Not published (`publish = false`). Used as a dev-dependency by the other
> crates.

## Contents

- [What it provides](#what-it-provides)
- [Examples](#examples)
- [Behaviour](#behaviour)
- [Using it from another crate](#using-it-from-another-crate)
- [Testing this crate](#testing-this-crate)
- [Limitations](#limitations)
- [Licence](#licence)

## What it provides

| Item | Purpose |
|---|---|
| `Rng` | xorshift64\* generator. `new(seed)`, `next_u64`, `range_i64(lo, hi)` (inclusive), `unit_f64`, `range_f64(lo, hi)` (half-open). |
| `Shrink` trait | Proposes simpler candidates for a failing value, roughly simplest first. Implemented for `i64`, `f64` and `(A, B)`. |
| `check` | Runs up to `cases` generated inputs through a property. Returns `Ok(())` or the first `Failure`, shrunk. |
| `assert_check` | As `check`, but panics with the seed, the case index, and the original and shrunk values. |
| `Failure<T>` | Holds `seed`, `case`, `original` and `shrunk`. Reproduce a failure by re-running with the same seed. |

## Examples

### A passing property

```rust
use pyxis_testkit::{assert_check, Rng};

#[test]
fn sums_are_non_negative() {
    assert_check(
        7,                                   // seed
        500,                                 // cases
        |r: &mut Rng| (r.range_i64(0, 1000), r.range_i64(0, 1000)),
        |(a, b)| a + b >= 0,
    );
}
```

### A failing property, shrunk

```rust
use pyxis_testkit::{check, Rng};

fn main() {
    let failure = check(42, 1000, |r: &mut Rng| r.range_i64(0, 1_000_000), |v| *v < 101)
        .unwrap_err();
    // `original` is whatever was first generated. `shrunk` is near the boundary, 101.
    println!("seed {}, case {}: {} -> {}", failure.seed, failure.case, failure.original, failure.shrunk);
}
```

### Floats

```rust
use pyxis_testkit::{check, Rng};

fn main() {
    let result = check(9, 1000, |r: &mut Rng| r.range_f64(-1e6, 1e6), |v| v.abs() < 10.0);
    assert!(result.is_err());
}
```

## Behaviour

- **Deterministic.** The same seed produces the same sequence. A seed of 0 is replaced with a
  fixed non-zero constant, because xorshift cannot leave zero.
- **Greedy shrinking.** On a failure, `check` takes the first candidate that still fails and
  repeats from there. It stops when no candidate fails, or after 10 000 candidate evaluations.
  The shrunk value is therefore a local minimum, not necessarily the global one.
- **Shrink candidates.** For integers: `0`, `v / 2` and `v - signum(v)`, keeping only those with
  smaller magnitude. For floats: `0.0`, `v / 2` and `trunc(v)`. Non-finite values do not shrink.
- **Ranges.** `range_i64` is inclusive on both ends and panics if `lo > hi`.
  `range_f64` is half-open, `[lo, hi)`.
- **No `unsafe` code.** The crate is `#![forbid(unsafe_code)]`.

## Using it from another crate

Add it as a dev-dependency:

```toml
[dev-dependencies]
pyxis-testkit = { path = "../pyxis-testkit" }
```

To write a generator for your own type, implement `Shrink` for it (`Clone` is required) and
return simpler candidates from `shrink`. Tuples up to pairs are supported by the crate. Larger
tuples or structs need their own implementation.

## Testing this crate

```sh
cargo test -p pyxis-testkit
```

The tests check that the generator is deterministic and stays in range, that a passing property
returns `Ok`, that an integer counterexample shrinks to the boundary, that a float counterexample
shrinks to a magnitude of at least the threshold, and that a pair shrinks on both sides.

## Limitations

- Shrinking is implemented for `i64`, `f64` and pairs only. There are no derived or generic
  generators.
- There is no coverage-guided search. This is random search with a fixed seed. For coverage-
  guided fuzzing, `cargo-fuzz` is planned but not set up (see the Phase 1 todo).
- Failures print the seed and case index. There is no persistence of failing inputs between runs.

## Licence

Dual-licensed under [MIT](../../LICENSE-MIT) OR [Apache-2.0](../../LICENSE-APACHE), as the
workspace is. Copyright (c) 2026 TPT Solutions.

See [CHANGELOG.md](CHANGELOG.md) for changes to this crate.
