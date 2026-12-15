# Security review: signing, enrolment, WebSocket, JSON, broker front end

Date: 2026-12-16 (S2 status updated the same day). Scope: the code in this repository as committed on `master`. Method: reading the
code paths, the tests written for them, and targeted experiments. No external audit. The
external audit of `tpt-crypto` and `tpt-crypto-rustls` is still a separate Phase 1 item. The requirements for `tpt-crypto` are in [tpt-crypto-requirements.md](tpt-crypto-requirements.md).

Severity is for the Phase 0 deployment shape: ingest on a private network, plain WebSocket, no TLS.

## Summary

| ID | Area | Finding | Severity | Status |
|---|---|---|---|---|
| S1 | Broker TCP | The TCP front end has no authentication. Anyone who can reach it can publish to `telemetry.validated` and skip ingest validation. | High if run | Fixed: the first frame must be AUTH with a pre-shared token (constant-time check, 5 s timeout). `spawn_server` refuses tokens under 16 bytes. Use TLS (`spawn_server_with`, S2) when it crosses an untrusted network. |
| S2 | Transport | No TLS. Signed payloads are not confidential, and an attacker on path can drop or delay them. | High on untrusted networks | Fixed: `pyxis-ingest` serves TLS 1.2 and 1.3 through `tpt-crypto-rustls` (`--cert` and `--key`). It refuses to start without TLS unless `--plain` is given. Broker TCP TLS is done too. Owner accepted the risk of no external audit on 2026-12-16 (see the S2 note below). |
| S3 | Replay | Dedup is a bounded window of (device, timestamp). A message signed earlier and replayed after the window has moved on is accepted if its motion checks pass. | Medium | Fixed. Timestamps outside ±5 minutes of server time are rejected with `CLOCK_SKEW`. |
| S4 | Timestamps | The first sample for a device has no motion check, so any timestamp is accepted. A far-future or far-past timestamp is stored as is. | Medium | Fixed by the same clock-skew window as S3. |
| S5 | DoS | 64 connections, each up to 120 s idle, with no per-address limit. One host can hold all slots. | Medium | Fixed: at most 8 connections per address by default (`max_per_address`). Refusals are drained, so the 503 is delivered. |
| S6 | DoS | One pipeline mutex is held during the broker append, which fsyncs on every message by default. A slow disk stalls all devices. | Low to medium | Partly fixed (2026-12-16). The pipeline has a lock per device, and the broker groups fsyncs across concurrent publishes, so a slow disk no longer blocks the checks of other devices, and one fsync covers a batch. Measured gain about 18% with fsync on (docs/performance.md). Still open: one fsync per batch remains on the publish path, and a slow disk still limits total throughput. Full fix: move the fsync off the publish path (acknowledge after a sync, without holding the log). |
| S7 | Info | `/healthz` and `/metrics` are unauthenticated on the ingest listener. They reveal volumes and rejection reasons, not secrets. | Low | Accepted by decision (2026-12-16): no auth on these paths. Keep the listener private. |
| S8 | Keys | Device secret keys are not handled here. Enrolment is a text file with public keys only. There is no enrolment API and no check of file permissions. | Medium | Partly fixed: on Unix the registry is refused if group or other users can write it. Windows relies on NTFS ACLs. The enrolment API is still a Phase 1 item. |
| S9 | Device claims | `validation.qf_lra_passed` and `spoofing_risk_score` are device claims. They are signed but not trusted. Downstream consumers must use topic membership (decision D5). | Low | Documented. |

## What was checked and holds

- **Signatures.** Ed25519 `verify_strict`, which rejects non-canonical encodings and small-order
  points. Verification runs over the canonical re-encoding, not over the raw input text. A test
  shows that a tampered field fails. Revoked keys are reported as `REVOKED` only if the signature
  verifies with them, so a revoked key cannot be used to authenticate.
- **Canonical form.** Encoding is idempotent (tested), so a signature over canonical bytes stays valid
  across decode and re-encode. Decimal rounding is fixed, so two devices with the same values sign the same bytes.
- **JSON parser.** Input is capped at 4096 bytes. Duplicate keys, unknown keys, string escapes,
  leading zeros, control characters and trailing data are rejected. `device_id` is limited to 64
  characters from `[A-Za-z0-9_:-]`. The decoder allocates nothing. Randomised tests (20 000 cases,
  including mutated valid input) find no panics. One panic was found and fixed in the NMEA parser,
  which is a separate path.
- **WebSocket framing.** Client frames must be masked, reserved bits are rejected, control frames
  are limited to 125 bytes and cannot be fragmented, and the 64-bit length must not set the high bit.
  Frame size is checked before the payload is allocated. Messages are capped at 64 KiB. Text must be
  valid UTF-8. A protocol error gets a close frame with code 1002.
- **Handshake.** The request head is capped at 8 KiB and must arrive within 5 s. The key must
  decode to 16 bytes. The accept value matches RFC 6455 test vectors.
- **Close handling.** The close frame is followed by a half-close and a drain, which avoids TCP RST
  dropping the close frame. The drain is capped at 64 KiB.
- **Registry parsing.** Strict: exact field count, hex key length, id charset, and duplicate
  keys rejected.
- **Broker log.** A torn tail is truncated, and CRC is checked on each read. Damage in earlier
  segments is a hard error. Random segment contents do not panic the reader. Consumer names are
  validated, which blocks path traversal in offset files. Topic names are validated.
- **Compression.** Decoder checks distance, length, declared size, output limit and CRC. Random
  and mutated input does not panic.

## Required before deployment

1. **S1.** Done: AUTH with a pre-shared token is required on every connection, and the server
   refuses to start without a token of at least 16 bytes. The token is one secret shared by all
   clients, not per client. Per-client keys, and a read-only mode for consumers, are not done.
   The broker TCP front end can run over TLS (`spawn_server_with`, `Client::connect_tls`), so the
   token is not sent in the clear. Plain `spawn_server` is for a trusted host only.
2. **S2.** Done, with an owner-accepted risk. Both the ingest WebSocket and the broker TCP front
   end use TLS 1.2 and 1.3 through `tpt-crypto-rustls`. The ingest refuses to start without TLS
   unless `--plain` is given. **Owner decision (2026-12-16):** the external audit of `tpt-crypto`
   and `tpt-crypto-rustls` is skipped, and the TLS stack is used in production anyway. This is a
   decision by the project owner. It is not a finding that the code is safe. Both READMEs describe
   the code as unaudited reference material. Ingest and broker must run on a private network, as
   the runbook says, and the risk must be revisited when an audit is done or the stack changes.
3. **S3 and S4.** Done. `Pipeline::with_time_window` rejects timestamps more than 5 minutes from
   server time (`DEFAULT_MAX_SKEW_MS`, enabled by the binary, `CLOCK_SKEW` verdict). The library
   default is off so that fixed-timestamp tests keep working. Still open: reporting the device
   clock offset to the device.
4. **S5.** Done. The per-address limit defaults to 8 connections, and the idle timeout defaults to
   120 s. Both are operator flags (`--max-per-address`, `--idle-timeout`). Decision (2026-12-16): keep
   both defaults. The repo does not yet record a device reporting interval, so there is nothing to
   shorten the timeout against. Revisit the idle timeout when the device schedule is set.

## Notes

- The clock window is off by default in the library. The binary turns it on. Tests that use
  fixed 1970-era timestamps therefore do not need to change; the window tests use a fixed clock.
- The load generator builds its own pipeline without the window, so it does not exercise the
  skew check.
- The fuzz tests are property tests, not coverage-guided fuzzing. cargo-fuzz needs nightly and is
  not set up in CI.
