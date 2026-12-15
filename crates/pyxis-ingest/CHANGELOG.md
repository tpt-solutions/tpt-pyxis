# Changelog

All notable changes to `pyxis-ingest` are recorded here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the crate follows
[Semantic Versioning](https://semver.org/spec/v2.0.0.html) from 0.1.0. Nothing has been released
yet, so every change is listed under Unreleased.

## [Unreleased]

### Added

- RFC 6455 WebSocket server on `std::net`: opening handshake, masked frame codec, fragmentation,
  ping, pong and close (`e405f93`).
- `sha1` and `base64` modules for the handshake, with RFC test vectors (`e405f93`).
- Validation pipeline: UTP decode, enrolment check, Ed25519 `verify_strict`, deduplication on
  `(device_id, timestamp)`, QF_LRA on each sample and on each transition, then publish to
  `telemetry.validated` (`e405f93`).
- Device registry, loaded from a text file, with key rotation (several keys per device) and
  revocation (`749941d`).
- Restart recovery: dedup and motion state are rebuilt from the accepted log (`749941d`).
- `/healthz` and `/metrics` endpoints, with Prometheus-format counters for verdicts, connections
  and handshakes (`749941d`).
- TLS for the WebSocket listener, with `--cert` and `--key`. TLS 1.2 and 1.3 with the tpt-crypto
  provider. The service refuses to start without TLS unless `--plain` is given (`74a5ef3`).
- `--idle-timeout` and `--max-per-address` operator flags (`9bbd0ca`).
- `loadgen` example: loopback load generator with throughput and latency percentiles
  (`e405f93`).
- Dockerfile and [runbook](../../docs/runbook.md) (`f20be2c`).

### Security

- Timestamps more than five minutes from server time are rejected as `CLOCK_SKEW`. This limits
  replay after the dedup window and far-future or far-past timestamps (`e227ad4`, findings S3
  and S4).
- At most 8 connections per source address by default. Refusals are drained, so the HTTP 503
  reaches the client (`808c1ba`, finding S5).
- The registry file is refused on Unix if group or other users can write it (`f20be2c`, finding S8).
  On Windows, the check relies on NTFS ACLs.
- HSTS on responses over TLS, for one year (`1155d3f`).
- TLS for the WebSocket listener (`74a5ef3`, finding S2). The provider is not audited, and the
  owner accepted that risk on 2026-12-16.

### Changed

- The pipeline locks per device rather than globally, so a slow broker write for one device does
  not stall others. This is a partial fix for finding S6 (`e57843e`). A test checks concurrent
  duplicates under the new locking (`9cf455c`).
- The TLS loader is shared with the broker through `pyxis_broker::tls` (`54cf229`).
- `tpt-crypto-rustls` is pinned by git revision, not a sibling path (`900aefe`).
- The load generator's clients share one loopback address (`ff2a7b4`).

### Tests

- Randomised WebSocket framing tests in `tests/fuzz_ws.rs` (`165c2de`, `749941d`).
- Operations tests for the connection limits (`808c1ba`, `749941d`).
- Restart tests in `tests/recovery.rs` (`749941d`).
- TLS listener tests in `tests/tls.rs`, including a test that an RSA certificate is refused
  (`74a5ef3`, `773c626`).
