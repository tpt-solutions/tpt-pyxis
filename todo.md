# tpt-pyxis TODO

Maintainer: TPT Solutions
License: MIT OR Apache-2.0 (outbound)
Inbound policy: MIT, BSD-2/3-Clause, Zlib, Unicode-DFS-2016, Unlicense, or zero-dependency crates only. No Apache-2.0-only code, dependencies, or infrastructure, and no exceptions. Apache-licensed third-party libraries are replaced with custom internals. Dual MIT OR Apache-2.0 crates are accepted under the MIT clause only (confirmed, O1).
Build tools (Gradle, Android SDK/NDK, Xcode, Rust toolchain) are permitted for development only and must not ship in any runtime artefact (confirmed, O3).

Decisions locked in:
- Monorepo, one Cargo workspace (core, broker, ingest, mobile, firmware)
- Ingest service in Rust, on std threads with custom networking (no tokio)
- Phase 0 wire format is JSON (UTP section 4), using a custom encoder and decoder. Binary (Protobuf or MessagePack) comes in Phase 2.
- Phase 0 mobile covers both Android and iOS. Bindings are custom (C ABI and JNI), not UniFFI.
- QF_LRA checks in Phase 0 are Rust runtime checks with custom property tests. SMT proofs come in Phase 3.
- Firmware is pure Rust no_std (esp-hal / embassy, see O1)
- Broker is an internal durable log with fan-out, written in Rust. NATS and Redis are not used.
- Ed25519 signing keys are per device, provisioned at enrolment. Ingest verifies against a registry of enrolled device public keys.

Replacements for Apache-2.0 items:

| Originally planned | Status | Replacement |
|---|---|---|
| UniFFI (MPL-2.0 / Apache-2.0 tooling) | Removed | Hand-written C ABI header for Swift. Hand-written JNI functions for Android. |
| `jni` crate (MIT OR Apache-2.0) | Removed | Custom JNI declarations in `mobile/android/native` |
| cbindgen (MPL-2.0) | Removed | Header written by hand and checked by a CI test |
| Kotlin stdlib, AndroidX (Apache-2.0) | Removed | Java wrapper using the Android platform API only. No AndroidX, no Kotlin runtime. |
| Swift packages from third parties | Removed | Apple platform frameworks only |
| tokio, tungstenite (MIT OR Apache-2.0) | Removed | std::net + threads, custom RFC 6455 WebSocket framing, custom SHA-1 and Base64 for the handshake |
| serde, serde_json (MIT OR Apache-2.0) | Removed | Custom JSON encoder and decoder for the fixed UTP schema |
| proptest / quickcheck (MIT OR Apache-2.0) | Removed | Custom property-test runner on a xorshift PRNG |
| nginx TLS proxy | Removed | rustls (dual MIT OR Apache-2.0, allowed under O1) with a `tpt-crypto` CryptoProvider. No C TLS library. |

---

## Phase 0: Design & Foundation

### 0.1 Foundation & Licensing
- [x] Create monorepo layout: `Cargo.toml` workspace, `crates/pyxis-core`, `crates/pyxis-ingest`, `crates/pyxis-broker`, `mobile/android`, `mobile/ios`, `firmware/`, `docs/`
- [x] Add `LICENSE-MIT` and `LICENSE-APACHE` with TPT Solutions copyright. Add the dual-license header to all source files.
- [x] Add `README.md` with project overview, license statement, and inbound policy
- [x] Write `deny.toml`: allow MIT, BSD-2-Clause, BSD-3-Clause, Zlib, Unicode-DFS-2016, Unlicense. Deny Apache-2.0 alone. Dual MIT OR Apache-2.0 passes only through the MIT clause (O1). *Written. The licence check is red until O5 (Unicode-3.0) is decided.*
- [x] Check licences of tpt-math-exact and tpt-math-linalg-fixed (0.2.0). Both MIT OR Apache-2.0, as are their runtime deps (num-bigint, num-integer, num-traits, tpt-math-numeric). Checked on crates.io metadata 2026-12-15. Still to do: confirm LICENSE files in the repo, and run cargo-deny on the resolved graph.
- [ ] Check the licence and transitive deps of `tpt-crypto` and its crates (tpt-crypto-sig, tpt-crypto-curve, tpt-crypto-hash, tpt-crypto-aead) against policy, then record the result in `docs/licensing.md` *Not done: tpt-crypto crates are not published on crates.io (404, 2026-12-15).*
- [ ] Add `cargo deny check` to CI and make it block merges *CI step exists but is red until O5 is decided.*
- [ ] Audit the license of every build tool and platform dependency. Record each decision in `docs/licensing.md`. Build tools: Gradle (Apache-2.0), Xcode, Rust toolchain, Android NDK. Permitted as dev-only tools (O3). Add a CI check that none of them is packaged into a shipped artefact. *Partly recorded in docs/licensing.md from general knowledge. Licence texts still need confirming, and the CI check that nothing ships is not written.*
- [x] Set up CI (format, clippy, tests, cargo-deny) for the Rust workspace *Workflow in `.github/workflows/ci.yml`. The deny job is red until O5 is decided.*
- [x] Implement the basic QF_LRA constraint checker in `pyxis-core`: max speed, max acceleration, timestamp delta bounds, coordinate range, altitude range
- [x] Custom property-test runner (xorshift PRNG, shrinking for integers and floats) in a `pyxis-testkit` crate. No external test-framework dependency.

### 0.2 Core Math Engine
- [x] NMEA 0183 parser: GGA, RMC, VTG, GSA (for HDOP), with checksum validation. Hand-written, or `nom` (MIT).
- [x] Binary UBX parser stub (u-blox), so the spec's GNSS target is covered
- [x] Haversine distance (`libm` for trig, MIT)
- [x] Vincenty distance, with a tolerance test against known geodesic pairs
- [x] 1D Kalman filter for speed and altitude
- [x] 2D Kalman filter for GNSS position + IMU acceleration fusion
- [x] Spoofing risk scorer, initial heuristic (jump detection, HDOP, speed/heading consistency). Output fills `validation.spoofing_risk_score`.
- [ ] Ed25519 signing of validated telemetry bundles. Evaluate `tpt-crypto-sig` (Ed25519) against `ed25519-dalek` (BSD-3-Clause), and prefer `tpt-crypto` for the same primitives if it passes review. Do not roll our own Ed25519. Verify the transitive dependency list against policy (O1). *Signing and verification done with ed25519-dalek 3.x (fallback). tpt-crypto not evaluable. O5 pending.*
- [x] Custom SHA-512 is not needed. Confirm the hash used by Ed25519 comes from an allowed crate (O1). *Ed25519 hash is `sha2` 0.11.3, used under its MIT clause.*
- [x] Custom UTP JSON encoder and decoder matching spec section 4. Strict parsing with size limits and rejection of unknown or duplicate keys.
- [x] Keep `pyxis-core` `no_std` compatible where feasible. Add a CI build for `thumbv7em-none-eabihf` or the ESP32 target.
- [x] Test vectors: recorded NMEA sentences, simulated IMU traces, and known spoofing patterns *NMEA: published sentences. IMU and spoofing traces are synthetic; no recorded field traces yet.*

### 0.3 Mobile SDK Prototype
- [x] C ABI layer for `pyxis-core`: a hand-written header (`pyxis.h`) and a `#[no_mangle] extern "C"` API. A CI test checks the header matches the Rust symbols.
- [x] Android: JNI bridge written by hand in `mobile/android/native`, built with the NDK *Built with NDK 27.1 for arm64-v8a, armeabi-v7a, x86 and x86_64 (`-Wall -Wextra -Werror`). The x86_64 build passes the bridge checks on an Android 35 emulator. All four ABIs now pass the device checks on emulators: x86_64 and arm64-v8a on Android 35 (arm64 translated on the x86 host), x86 and armeabi-v7a on an Android 30 x86 image (armeabi-v7a translated). No real ARM device has been run.*
- [x] Android: Java wrapper using the platform API only (no Kotlin runtime, no AndroidX). Gradle module, build, and test on an emulator. *Gradle build in mobile/android: `settings.gradle`, `sdk/` (the library) and `app/` (the on-device check app). `./gradlew :app:assembleDebug` builds the APK, `:app:hostCheck` runs the host checks, and the device scripts run the Gradle APK on the Android 35 emulator. The Gradle build is dev tooling only (O3).*
- [x] Android: background foreground-service with a persistent notification (platform `android.app` APIs) *`PyxisService`, location-type foreground service, runs the mock fix stream through the checks once a second. Verified on an Android 35 emulator (`scripts/run-device-check.sh`): in the foreground, logs samples, rejects the injected jump, notification posted.*
- [x] Android: battery optimisation handling (exemption request flow, Doze behaviour notes) *Exemption request flow in `BatteryExemption`, and the whitelist check. `scripts/doze-check.sh` forces deep idle on an emulator (API 35): the service keeps sampling, and the exemption is reported correctly. Open: a field test with real GNSS in Doze, and a Google Play policy decision on the direct exemption request before any store release (see mobile/android/README.md).*
- [x] Android: mock GNSS and IMU source feeding the core *`MockGnssSource` (speed profile 10 to 25 m/s, with injected jumps) and `MockImuSource` (longitudinal acceleration from the same `MockTrack` profile) feed the validator; the service fuses them per fix. Host checks cover the fused path.*
- [ ] iOS: Swift wrapper calling the C header through a module map. Apple frameworks only, no SwiftPM third-party packages. *Scaffolding written in mobile/ios (Package.swift, CPyxis module map, PyxisCore wrapper). UNVERIFIED: no Xcode on the machine it was written on. The Rust iOS library builds for aarch64-apple-ios.*
- [ ] iOS: background location and motion handling, with the required entitlements
- [ ] iOS: mock GNSS and IMU source feeding the core *Scaffolding written (MockTrack, MockGnssSource, MockImuSource, Validator), ports of the Android classes. UNVERIFIED: not compiled.*
- [ ] Both platforms: write a signed JSON UTP payload from the mock source *Android done: `TelemetryPayload` builds canonical UTP, signed by pyxis-core over JNI (ABI 3), and the service buffers these. Rust verifies a Java-signed payload. iOS not started.*
- [ ] Both platforms: local append-only log for offline buffering (basic, no sync yet). Reuse the broker's log format where practical. *Android done: `OfflineLog` uses the broker's on-disk format and reads and writes its files, cross-checked both ways against `log.rs` on the host. The service buffers accepted fixes as signed UTP payloads. iOS not started.*
  *iOS: `OfflineLog.swift` written in the same format (unverified, not compiled).*
- [ ] Device key generation and secure storage (Android Keystore, iOS Keychain). Enrolment stub. *Android: the Ed25519 seed is wrapped by an AES-GCM key held in the Keystore, because the emulator (API 35) has no Ed25519 Keystore keys. This deviates from "keys in Keystore". Accepted for now by the owner (2026-12-16), to be replaced by Keystore Ed25519 when the platform supports it (see mobile/android/README.md). Enrolment stub done on Android: the service writes the registry line to a request file for an operator to copy into the ingest registry. No enrolment API yet (Phase 0.4). iOS: scaffolding written (seed in the Keychain, ThisDeviceOnly, unverified; Ed25519 cannot be in the Secure Enclave).*

### 0.4 Ingestion Service and Internal Broker
- [x] `pyxis-broker`: append-only log per topic, with segment files, CRC per record, and fsync policy
- [x] `pyxis-broker`: consumer offsets, replay from offset, retention policy
- [x] `pyxis-broker`: in-process fan-out to subscribers, with backpressure
- [x] `pyxis-broker`: network front end over TCP (custom framing) for remote publishers and subscribers
- [x] `pyxis-broker`: unit tests for crash recovery (truncated segment, partial write) and replay
- [x] `pyxis-ingest`: custom RFC 6455 WebSocket server on std::net. Includes the SHA-1 and Base64 needed for the handshake, each with test vectors from the RFC.
- [x] `pyxis-ingest`: request limits (frame size, connection count, handshake timeout) to resist resource exhaustion
- [ ] Deployment: TLS on the `pyxis-ingest` WebSocket and broker TCP front ends, served by rustls with the `tpt-crypto` provider (see O4). No nginx or other proxy layer. *Ingest and broker TCP done (2026-12-16): `--cert`/`--key`, TLS 1.2 and 1.3, refuses to start without TLS unless `--plain`. Provider is unaudited; the owner accepted that risk on 2026-12-16 (audit skipped), so keep it on a private network.*
- [x] `pyxis-ingest`: verify the Ed25519 signature against the enrolled device key registry
- [x] `pyxis-ingest`: run `pyxis-core` QF_LRA constraints on every payload. Reject with a reason code.
- [x] `pyxis-ingest`: publish accepted payloads to the broker topic `telemetry.validated`
- [x] `pyxis-ingest`: deduplication by (device_id, timestamp_utc)
- [x] Device enrolment registry (storage choice to be decided in Phase 0.4 design) *Decided: text file, loaded at start-up (decision D4).*
- [x] Load test: target throughput and latency numbers written into `docs/performance.md` *Loopback, one host, see docs/performance.md. No target is set yet; the spec does not give one.*

### 0.5 Ecosystem Hookup
- [ ] `tpt-ruc-nz`: replace standalone NMEA and Haversine code with `pyxis-core` as a dependency
- [ ] `tpt-ruc-nz`: regression test that RUC distance matches the old implementation within tolerance
- [x] `docs/integration/tpt-ruc-nz.md`: integration path *Path documented. Code change is in the other repository.*
- [x] `docs/integration/tpt-transport.md`: integration path. Consumer subscribes to `telemetry.validated`. PHP backend stops parsing raw GPS. *Path documented, including the transport choice. Code change is in the other repository.*
- [x] Phase 0 exit review: check every spec section 7 deliverable against the code and docs *Review written. Exit is gated: see gaps in docs/phase0-review.md.*

---

## Phase 1: Production Hardening

- [ ] Add a server-side TLS 1.3 (and 1.2) provider to `tpt-crypto-rustls`. Today it is client-only (O4).
- [ ] TLS hardening for the ingest and broker front ends: TLS 1.2 minimum, certificate renewal process, HSTS on the HTTP upgrade path *TLS 1.2 minimum done for ingest. HSTS done on TLS responses (`/healthz`, `/metrics`; one year). Certificate renewal not done. Broker TCP TLS is done.*
- [ ] Record the TLS dependency chain (rustls, the tpt-crypto provider, and their transitive deps) in `docs/licensing.md`
- [ ] External audit of `tpt-crypto` and `tpt-crypto-rustls`. **Skipped by owner decision (2026-12-16):** TLS is used in production without it, as an accepted risk. Both READMEs say they are unaudited reference code.
- [ ] Write our own `deny.toml`, stricter than the tpt-crypto one. That file allows Apache-2.0 alone, which our policy forbids.
- [ ] Mobile offline sync: buffer, compress, validate during outages, sync on reconnect
- [x] Log compression for offline buffers (custom, zero-dependency)  *Done as `pyxis-compress` (LZ77, CRC-checked, bounded output). Not yet wired into the mobile offline buffer, which is not started.*
- [x] Key rotation and device revocation *Rotation and revocation in the registry file. Enrolment API and key storage on devices are not done.*
- [ ] Observability: metrics, structured logs, health endpoints for ingest and broker (custom, no external crates) *Partly done: /metrics and /healthz on the ingest listener. Structured logs and broker and consumer metrics are not done.*
- [x] Security review of signing, enrolment, the custom WebSocket, JSON parser, and broker network front end  *Review in docs/security-review.md. Findings S1 to S9 recorded. S1, S3, S4 and S5 are fixed. S2 (TLS) remains open and must be fixed before deployment.*
- [x] Fuzz testing: NMEA parser, UBX parser, UTP JSON decoder, WebSocket framing, broker segment reader  *Randomised property tests for every listed parser (not coverage-guided). Found and fixed one NMEA panic. cargo-fuzz is not set up.*
- [ ] Deployment: container images and runbook *Image builds and runs (smoke-tested 2026-12-16 on Docker Desktop, with a named-volume registry). Runbook in docs/runbook.md. Not done: pushing to a registry, a CI image build, and an orchestrator health check.*
- [ ] Documentation pass across all crates

## Phase 2: Hardware and Binary Wire Format

- [ ] Binary wire format (Protobuf or MessagePack, custom encoder) for low-bandwidth ESP32 transmissions. Pick one and record the decision.
- [ ] `pyxis-firmware`: pure Rust no_std target for ESP32 (esp-hal / embassy, see O1)
- [ ] `pyxis-firmware`: UART/SPI ingestion from u-blox GNSS
- [ ] `pyxis-firmware`: packet framing and transmission. MQTT 3.1.1 client written in-house. HTTP client written in-house for cellular or Wi-Fi.
- [ ] Firmware Ed25519 signing with a per-device key in flash or secure element
- [ ] Hardware-in-the-loop test on a real ESP32 and u-blox module
- [ ] Replace the planned ESP32 node in `tpt-ruc-nz` with `pyxis-firmware`
- [ ] Ingest: accept the binary format alongside JSON

## Phase 3: Formal Verification

- [ ] Encode the QF_LRA constraints as SMT-LIB
- [ ] Choose a solver and check its license against policy (Z3 is MIT, but confirm the bundled build contains no Apache-licensed code)
- [ ] Prove the constraint set in CI
- [ ] Link the proof artifacts to the runtime checker, so the code and the proofs stay in sync
- [ ] Publish a verification report in `docs/verification/`

## Phase 4: Integration Cutover

- [ ] `tpt-transport`: consume `telemetry.validated` in a new service, separate from the PHP backend
- [ ] `tpt-transport`: move the driver and passenger PWA map feeds to the new stream
- [ ] `tpt-transport`: retire PHP GPS parsing and the high-frequency DB writes
- [ ] Load test the full chain (device to broker to consumer) under fleet-scale traffic
- [ ] Cutover plan with a rollback path

## Phase 5: Platform Expansion (optional)

- [ ] Additional device types, using the same UTP contract
- [ ] Public release of the open dual-licensed crates, with the license audit repeated before publish

---

## Open questions

- [x] **O1: Dual-licensed crates.** Resolved: yes. MIT OR Apache-2.0 crates stay allowed under the MIT clause.
- [x] **O2: TLS.** Resolved: nginx terminates TLS in front of the ingest service, bound to loopback. Custom TLS and rustls are not used.
- [x] **O4: TLS path.** Resolved: rustls with a `tpt-crypto` CryptoProvider, chosen over nginx on LibreSSL. Gaps: `tpt-crypto-rustls` is client-only today, and both it and `tpt-crypto` are unaudited. Gated by the Phase 1 audit task.
- [x] **O3: Build tools and platform SDKs.** Resolved: permitted if used only for development, and never shipped in a runtime artefact.
- [x] **O5: Unicode-3.0 for build-time crates.** Resolved 2026-12-16: Unicode-3.0 added to the allow list (option a). `ed25519-dalek` 3.x pulls `unicode-ident` 1.0.27 (`(MIT OR Apache-2.0) AND Unicode-3.0`) through its proc-macro chain. Unicode-3.0 is not on the inbound list. Choose: (a) add Unicode-3.0 to the allow list in this file, `deny.toml` and README, or (b) drop the Ed25519 dependency. Until this is decided, `cargo deny check licenses` and the CI deny job fail. See docs/licensing.md.
