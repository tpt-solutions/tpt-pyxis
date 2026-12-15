# pyxis-core

The `no_std` core of tpt-pyxis: GNSS sentence parsing, geodesy, sensor fusion, physical
plausibility checks (QF_LRA), the Unified Telemetry Protocol (UTP) codec, Ed25519 signing, and a
C ABI for the mobile SDK.

The crate is written to run on firmware as well as on servers. It needs no allocator for its
parsers and maths, uses `libm` for trigonometry, and contains no `unsafe` code except in the
optional `ffi` module.

> **Status:** Phase 0. Not published (`publish = false`). See the
> [workspace README](../../README.md) and [todo.md](../../todo.md) for what is done.

## Contents

- [Features](#features)
- [Modules](#modules)
- [Examples](#examples)
- [Design notes](#design-notes)
- [Building](#building)
- [Testing](#testing)
- [Limitations](#limitations)
- [Licence](#licence)

## Features

| Feature | Default | Adds |
|---|---|---|
| (none) | yes | Parsers, geodesy, filters, spoofing score, QF_LRA, UTP codec. No dependencies beyond `libm`. |
| `sign` | no | Ed25519 signing and strict verification of UTP payloads (`ed25519-dalek`, BSD-3-Clause). |
| `ffi` | no | `extern "C"` functions and `#[repr(C)]` structs for the Android and iOS SDKs. The header is [`mobile/include/pyxis.h`](../../mobile/include/pyxis.h). |

## Modules

| Module | What it provides |
|---|---|
| `nmea` | NMEA 0183 parser for GGA, RMC, VTG and GSA sentences. Checksum validation. Allocation-free; fields borrow from the input line. |
| `ubx` | u-blox UBX frame envelope: sync bytes, class, id, length, payload and Fletcher-8 checksum. Frame encoding. Message payloads are not decoded yet. |
| `geo` | Haversine distance and initial bearing (spherical Earth, mean radius 6 371 008.8 m) and Vincenty's inverse formula on WGS-84. |
| `kalman` | `Kalman1D` for speed and altitude. `Kalman2D` fuses GNSS position with IMU acceleration as a control input, in a local planar frame, state `[px, vx, py, vy]`. |
| `spoof` | `Scorer`: a heuristic spoofing risk in [0, 1] from three signals: implied jump speed, HDOP, and heading against the direction of motion. |
| `qf_lra` | Runtime form of the QF_LRA physical constraints: coordinate and altitude range, speed, acceleration, timestamp gaps. Returns a `Reason` code. `DEFAULT_LIMITS` holds the reference bounds. |
| `utp` | UTP JSON encoder and decoder for the Phase 0 schema (spec section 4). Strict: input is capped at 4096 bytes, and unknown or duplicate keys are rejected. |
| `sign` (feature) | `public_key`, `sign`, `verify`, and hex helpers. Verification uses `verify_strict`. |
| `ffi` (feature) | C ABI for the mobile SDKs. `ABI_VERSION` is 1. Any change to the exported functions or structs needs a bump. |

### QF_LRA bounds

`DEFAULT_LIMITS` is the single source of truth for the physical bounds. Phase 3 will encode the
same constraints as SMT-LIB.

| Constraint | Default |
|---|---|
| Maximum speed | 90 m/s (about 324 km/h) |
| Maximum acceleration magnitude | 25 m/s² (about 2.5 g) |
| Gap between consecutive samples | 1 ms to 60 s |
| Altitude | -500 m to 9000 m |

## Examples

### Distance and plausibility

```rust
use pyxis_core::geo::haversine_m;
use pyxis_core::qf_lra::{check, Reason, Sample, DEFAULT_LIMITS};

fn main() {
    let metres = haversine_m(-36.8485, 174.7633, -41.2865, 174.7762);
    println!("{:.0} m", metres);

    let prev = Sample {
        timestamp_ms: 0,
        lat: -36.8485,
        lon: 174.7633,
        alt_m: 20.0,
        speed_ms: 15.0,
        accel_ms2: 0.5,
    };
    let next = Sample {
        timestamp_ms: 1000,
        lat: -36.8486,
        lon: 174.7634,
        alt_m: 20.0,
        speed_ms: 15.2,
        accel_ms2: 0.2,
    };
    // `None` checks the sample on its own; `Some(&prev)` also checks the transition.
    assert_eq!(check(Some(&prev), &next, &DEFAULT_LIMITS), Reason::Accepted);
}
```

### NMEA sentences

```rust
use pyxis_core::nmea::{checksum, parse};

fn main() {
    let body = "GPGGA,123519,4807.038,N,01131.000,E,1,08,0.9,545.4,M,46.9,M,,";
    let line = format!("${}*{:02X}", body, checksum(body));
    let sentence = parse(&line).expect("valid checksum");
    let _ = sentence;
}
```

### Kalman fusion

```rust
use pyxis_core::kalman::Kalman2D;

fn main() {
    // Initial position (0, 0), position variance 25 m², velocity variance 1, process noise 0.5.
    let mut kf = Kalman2D::new(0.0, 0.0, 25.0, 1.0, 0.5);
    kf.predict(0.0, 0.0, 1.0); // IMU acceleration (m/s²) over 1 s
    kf.update_position(1.2, -0.4, 4.0); // GNSS fix with variance 4 m²
    let (x, y) = kf.position();
    println!("fused position: {x:.2}, {y:.2}");
}
```

### Signed UTP payloads

With the `sign` feature, `pyxis_core::sign` signs the canonical UTP encoding with an Ed25519
secret key. `utp::encode(&utp, false, buf)` produces the bytes that are signed, which is the
canonical form without the `signature` member. A verifier decodes the payload, re-encodes it the
same way, and checks the signature over those bytes. See `pyxis-ingest` for the full path.

## Design notes

- **Canonical UTP form.** `utp::encode` writes keys in spec order, with no whitespace and fixed
  precision (`DEC_COORD` = 7 decimal places for coordinates, `DEC_ALT` = 2 for altitude, and so
  on). Decoding and re-encoding yields the same bytes, so signatures over the canonical form are
  stable.
- **Strict decoding.** The UTP decoder rejects input over `MAX_INPUT_LEN` (4096 bytes), unknown
  keys, duplicate keys and out-of-range values. Every parser has randomised robustness tests.
- **Device claims are not trusted.** `validation.qf_lra_passed` and `spoofing_risk_score` are
  signed device claims. Consumers must rely on topic membership, which the ingest service sets
  only after its own checks (decision D5 and security finding S9).
- **Spoofing score is a heuristic.** Its weights are a starting point. They are to be tuned on
  recorded traces, and none are recorded yet.
- **Filters use synthetic data.** The Kalman filters are tested on noise-free and
  constant-acceleration cases only.
- **Hand-written parsers and codec.** No `serde` and no `nom`. The codec is small and fixed in
  shape, and this keeps the dependency tree at `libm` (plus `ed25519-dalek` under `sign`).

## Building

```sh
# Host build, all features
cargo build -p pyxis-core --all-features

# Firmware-class target (no_std, no allocator)
rustup target add thumbv7em-none-eabihf
cargo build -p pyxis-core --target thumbv7em-none-eabihf
cargo build -p pyxis-core --target thumbv7em-none-eabihf --features sign
```

The minimum supported Rust version is 1.84, from the workspace manifest.

## Testing

```sh
cargo test -p pyxis-core --all-features
```

The tests cover:

- NMEA sentences with published checksums, and randomised input that must never panic (this
  found and fixed a panic on a multibyte address field);
- Vincenty distance against the published Flinders Peak to Buninyong result;
- Kalman filters on synthetic traces;
- UTP round trips and idempotent re-encoding;
- signature verification, including rejection of tampered payloads;
- the C header in `mobile/include/pyxis.h` against the Rust symbols (`tests/ffi_header.rs`).

## Limitations

- UBX message payloads (for example NAV-PVT) are not decoded. Only the frame envelope is.
- The filters and the spoofing scorer have not been checked against field recordings.
- No Android or iOS SDK uses the C ABI yet.
- Signing relies on `ed25519-dalek`. The `tpt-crypto` primitives named in the todo cannot be
  evaluated because they are not published.

## Licence

Dual-licensed under [MIT](../../LICENSE-MIT) OR [Apache-2.0](../../LICENSE-APACHE), as the
workspace is. Copyright (c) 2026 TPT Solutions.

See [CHANGELOG.md](CHANGELOG.md) for changes to this crate.
