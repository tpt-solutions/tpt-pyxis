# Changelog

All notable changes to `pyxis-testkit` are recorded here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the crate follows
[Semantic Versioning](https://semver.org/spec/v2.0.0.html) from 0.1.0. Nothing has been released
yet, so every change is listed under Unreleased.

## [Unreleased]

### Added

- `Rng`: deterministic xorshift64\* generator, with `range_i64` (inclusive), `unit_f64` and
  `range_f64` (half-open). A zero seed is replaced with a fixed non-zero value (`4cca659`).
- `Shrink` trait, implemented for `i64`, `f64` and pairs `(A, B)` (`4cca659`).
- `check`: runs generated cases through a property, and returns the first failure shrunk, with its
  seed and case index. Shrinking stops after 10 000 candidate evaluations (`4cca659`).
- `assert_check`: panics with the shrunk counterexample on failure (`4cca659`).
- `#![forbid(unsafe_code)]` and no dependencies (`4cca659`).
