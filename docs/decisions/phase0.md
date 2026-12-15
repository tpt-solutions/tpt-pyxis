# Phase 0 decisions

Each entry gives the decision, why, and what it means for later work.

## D1. JSON wire format for UTP (Phase 0), canonical form

- **Decision:** UTP is JSON, with a hand-written encoder and decoder (`pyxis_core::utp`). Keys appear in spec order, with no whitespace. Numbers use fixed decimal places: lat/lon 7, altitude and HDOP 2, speed and acceleration 3, heading 2, spoofing score 3.
- **Why:** serde is not allowed (todo: zero external dependencies). Fixed precision makes signatures reproducible.
- **Signature rule:** the Ed25519 signature covers the canonical encoding with the `signature` member removed. A verifier decodes, re-encodes without the signature, and verifies. The encoding is idempotent (tested).
- **Strictness:** input over 4096 bytes, unknown keys, duplicate keys, string escapes, leading zeros, and trailing data are all rejected.

## D2. Ed25519 via ed25519-dalek 3.x

- **Decision:** `ed25519-dalek` 3.x (BSD-3-Clause) with `verify_strict`. Behind the `sign` feature.
- **Why:** `tpt-crypto` is not published (see [licensing](../licensing.md)). The todo names ed25519-dalek as the fallback. Version 2.x was rejected because of RUSTSEC-2026-0620.

## D3. Device type list includes mobile_android (decision for confirmation)

- **Decision:** `device_type` accepts `mobile_ios`, `mobile_android`, and `esp32_tracker`.
- **Why:** spec section 4 lists only `mobile_ios` and `esp32_tracker`, but the Android SDK is in scope (todo 0.3).
- **Action:** the maintainer should confirm this addition to the contract.

## D4. Device registry is a text file (interim)

- **Decision:** the enrolled-device registry is a text file (`device_id  public_key_hex` per line), loaded at start-up. Duplicates are rejected.
- **Why:** todo 0.4 leaves the storage choice to this phase. The file is simple to audit and needs no database. Enrolment, rotation and revocation (Phase 1) need a real store.
- **Consequence:** the registry is read once. Adding a device requires a restart.
- **Update (Phase 1):** a device may now have several keys. A line with the `revoked` marker
  retires a key. A signature made only with a revoked key is rejected as `REVOKED`. Rotation is
  "add the new key, then revoke the old one". Enrolment through an API is still open.

## D5. Only accepted payloads are published, as received

- **Decision:** `telemetry.validated` carries the original accepted text, not a re-encoded copy.
- **Why:** downstream consumers can re-verify the signature.
- **Consequence:** `validation.qf_lra_passed` and `spoofing_risk_score` in that text are device claims. Ingest recomputes QF_LRA but does not rewrite the claim. Consumers should trust membership of the topic, not those fields.

## D6. Duplicate detection is an in-memory bounded window

- **Decision:** dedup keys are `(device_id, timestamp_utc)`, kept in a bounded window (default 100 000 entries, FIFO eviction).
- **Update (Phase 1):** on start-up the pipeline rebuilds the dedup window and each device's last
  accepted sample from `telemetry.validated` (`Pipeline::recover_from`). A restart no longer reopens
  the replay gap. The window is still bounded and is not stored separately. The rebuild reads the
  whole topic, so start-up time grows with the log. A snapshot is the next step if that matters.

## D7. One pipeline lock

- **Decision:** the pipeline holds one mutex for per-device state, dedup, and publish.
- **Why:** this keeps publish order per device simple and correct. The cost is that all devices are serialised.
- **Measured:** see [performance](../performance.md). The lock has not been the bottleneck so far. `fsync` is.
- **Next step if needed:** shard state by device id.

## D8. Broker storage and framing

- **Decision:** the internal broker uses segment files with a per-record CRC-32 and implicit offsets. Its TCP front end uses length-prefixed binary frames. NATS and Redis are not used (already locked in todo).
- **Durability default:** `fsync` on every append. `EveryN` and `Never` are available, but the ingest binary uses `Always`.
- **Recovery:** a torn or corrupt tail in the last segment is truncated. Damage elsewhere is a hard error.

## D9. Custom WebSocket and HTTP handshake

- **Decision:** RFC 6455 is implemented directly on `std::net`: handshake, masking rules, fragmentation, ping/pong and close. Extensions (permessage-deflate) are not negotiated.
- **Limits:** handshake 8 KiB, frame 64 KiB, message 64 KiB, 64 connections, 5 s handshake timeout, 120 s idle timeout. All are configurable.
- **Close behaviour:** close frames are followed by a half-close and a short drain. Without the drain, TCP RST can discard the close frame.

## D10. TLS is deferred

- **Decision:** the ingest service has no TLS in Phase 0. Bind to loopback or a private network only.
- **Why:** the planned path (rustls with the tpt-crypto provider) depends on the Phase 1 audit, and that crate is not yet published.

- **Update (2026-12-16):** TLS is implemented in `pyxis-ingest` through `tpt-crypto-rustls` (`--cert`/`--key`, TLS 1.2 and 1.3). The ingest refuses to start without TLS unless `--plain` is given. Broker TCP TLS is done too (`pyxis_broker::net::spawn_server_with`, `Client::connect_tls`). The provider is unaudited. The owner skipped the audit and accepted the risk on 2026-12-16 (see `docs/licensing.md`); keep both front ends on a private network.

## D11. NMEA RMC two-digit years

- **Decision:** years 80 to 99 map to 19xx, and 00 to 79 map to 20xx.
- **Why:** NMEA gives only two digits. The test vector is from 1994.

## D12. Strict NMEA checksums

- **Decision:** a sentence without a `*hh` checksum is rejected.
- **Why:** the spec requires checksum validation. Unchecksummed sentences are not trusted.
