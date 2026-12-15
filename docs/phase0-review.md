# Phase 0 exit review

Checked against spec section 7 (Phase 0 deliverables) and the Phase 0 items in todo.md, on 2026-12-15.

## Spec section 7 deliverables

| Phase | Spec deliverable | Status | Evidence / gap |
|---|---|---|---|
| 0.1 | Initialise repo | **Done** | Cargo workspace, five crates, licence files, README. |
| 0.1 | Configure cargo-deny (strict MIT/BSD/Zlib only) | **Partly done** | `deny.toml` written. Advisories, bans and sources pass. Licence check fails on `unicode-ident` (Unicode-3.0), which needs a decision (O5). |
| 0.1 | Basic QF_LRA constraint checker in pure Rust | **Done** | `pyxis_core::qf_lra`: speed, acceleration, timestamp bounds, coordinate and altitude range, implied speed, speed change. |
| 0.2 | NMEA parsing | **Done** | GGA, RMC, VTG, GSA, with checksums. Published sentences as test vectors. |
| 0.2 | Haversine and Vincenty | **Done** | Vincenty checked against the published Flinders Peak to Buninyong result. |
| 0.2 | 1D and 2D Kalman filter for GNSS and IMU fusion | **Done, synthetic data only** | Tested on noise-free and constant-acceleration cases. No recorded field traces. |
| 0.3 | UniFFI bindings for Android | **Changed by decision, not done** | UniFFI was replaced with a hand-written C ABI (todo). The C ABI exists and is checked against its header. No Android code. |
| 0.3 | Minimal background service reading mock GNSS/IMU | **Not done** | No Android or iOS code. |
| 0.3 | Signed JSON payload output | **Done in core, not on device** | Signing and UTP encoding work in `pyxis-core`. Nothing runs on a device. |
| 0.4 | Ingestion service accepting WebSocket connections | **Done** | RFC 6455 on `std::net`, with RFC test vectors and end-to-end tests. |
| 0.4 | Verify signatures and constraints | **Done** | Ed25519 `verify_strict` against the registry, then QF_LRA. |
| 0.4 | Publish to a local topic | **Done** | `telemetry.validated` in the internal broker (NATS and Redis replaced by decision). |
| 0.5 | Modify tpt-ruc-nz to use pyxis-core | **Not done** | Other repository. Path documented in [integration/tpt-ruc-nz.md](integration/tpt-ruc-nz.md). |
| 0.5 | Document the tpt-transport integration path | **Done (document only)** | [integration/tpt-transport.md](integration/tpt-transport.md). |

## Gaps that block Phase 0 exit

1. **Licence decision (O5).** `unicode-ident` needs Unicode-3.0 on the inbound list, or the
   Ed25519 dependency needs to go. Until then the licence check, and the CI step that depends on it,
   fail.
2. **No mobile SDK.** The Android and iOS work in 0.3 (service, battery handling, mock sources,
   on-device log, key storage, enrolment) has not started. Neither platform SDK is in this environment.
3. **tpt-ruc-nz.** The replacement and the regression test need that repository.
4. **TLS.** Not in Phase 0 (decision D10).

## What is verified

- `cargo test --workspace --all-features`: all tests pass (103 at the time of writing).
- `cargo clippy --workspace --all-targets --all-features -- -D warnings`: clean.
- `cargo fmt --all -- --check`: clean.
- `pyxis-core` builds for `thumbv7em-none-eabihf`, with and without `sign`.
- `cargo deny check advisories bans sources`: pass. Licences: see gap 1.
- Load test (loopback, one host): see [performance](performance.md).

## Recommendation

Resolve O5 first, since it blocks the CI. Then decide whether the mobile SDK is a Phase 0 exit
requirement or moves to Phase 1. The core, broker and ingest are in a state to build on. Phase 1
(hardening) needs TLS, device key rotation, and persisted dedup.
