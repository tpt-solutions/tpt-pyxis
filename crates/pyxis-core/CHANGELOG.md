# Changelog

All notable changes to `pyxis-core` are recorded here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the crate follows
[Semantic Versioning](https://semver.org/spec/v2.0.0.html) from 0.1.0. Nothing has been released
yet, so every change is listed under Unreleased.

## [Unreleased]

### Added

- `nmea` module: NMEA 0183 parser for GGA, RMC, VTG and GSA sentences, with checksum validation
  (`2345e9a`).
- `ubx` module: u-blox UBX frame envelope, with sync bytes, class, id, length and Fletcher-8
  checksum, plus frame encoding. Message payloads are not decoded (`2345e9a`).
- `geo` module: Haversine distance and initial bearing, and Vincenty's inverse formula on WGS-84
  (`2345e9a`).
- `kalman` module: `Kalman1D` for speed and altitude, and `Kalman2D` for GNSS position fused with
  IMU acceleration (`2345e9a`).
- `spoof` module: `Scorer`, a heuristic spoofing risk from implied jump speed, HDOP and heading
  consistency (`2345e9a`).
- `qf_lra` module: runtime QF_LRA checks for coordinate and altitude range, speed, acceleration
  and timestamp gaps, with `DEFAULT_LIMITS` (`2345e9a`).
- `utp` module: strict JSON encoder and decoder for the Phase 0 UTP schema, with canonical
  output and a 4096-byte input limit (`2345e9a`).
- `sign` feature: Ed25519 signing and `verify_strict` for UTP payloads, using `ed25519-dalek`
  (`2345e9a`).
- `ffi` feature: C ABI for the mobile SDKs, with `ABI_VERSION` 1. A test checks the functions
  against `mobile/include/pyxis.h` (`2345e9a`).
- `no_std` build for firmware-class targets, with no allocator needed by the parsers and maths
  (`2345e9a`).

### Fixed

- NMEA parser panicked on a multibyte character in an address field. Found by the randomised
  parser tests and fixed (`165c2de`).

### Tests

- Randomised robustness tests for every parser: NMEA, UBX and the UTP decoder (`165c2de`,
  `749941d`).
