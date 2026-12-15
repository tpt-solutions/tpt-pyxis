# Changelog

All notable changes to `pyxis-compress` are recorded here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the crate follows
[Semantic Versioning](https://semver.org/spec/v2.0.0.html) from 0.1.0. Nothing has been released
yet, so every change is listed under Unreleased.

## [Unreleased]

### Added

- `compress`: greedy LZ77 with a 64 KiB window and a four-byte hash, in the `PZ1` container format
  with a CRC-32 of the original data (`1c31dd4`).
- `decompress`: bounded decoder. It checks the output limit, every match distance, the declared
  length and the CRC before returning data (`1c31dd4`).
- `Error` enum with `BadMagic`, `Truncated`, `BadDistance`, `OutputTooLarge`, `LengthMismatch` and
  `ChecksumMismatch`, implementing `Display` and `std::error::Error` (`1c31dd4`).
- Randomised robustness tests in `tests/fuzz.rs` (`1c31dd4`).
- `#![forbid(unsafe_code)]` and no dependencies (`1c31dd4`).

### Known issues

- `compress` does not check that the input is under 4 GiB. The length field is `u32`, so a larger
  input would be written with a wrong length. Callers must split large buffers until this is fixed.
