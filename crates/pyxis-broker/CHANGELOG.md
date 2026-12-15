# Changelog

All notable changes to `pyxis-broker` are recorded here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the crate follows
[Semantic Versioning](https://semver.org/spec/v2.0.0.html) from 0.1.0. Nothing has been released
yet, so every change is listed under Unreleased.

## [Unreleased]

### Added

- `log` module: append-only segmented log per topic, with a CRC-32 per record, crash recovery
  that cuts off a torn tail, retention (`KeepAll` and `MaxSegments`), and consumer offsets
  (`c2d50c6`).
- `FsyncPolicy` with `Always`, `EveryN` and `Never`. `Always` is the default (`c2d50c6`).
- `broker` module: named topics, in-process fan-out to subscribers with bounded queues, and
  publisher backpressure when a queue is full (`c2d50c6`).
- `net` module: TCP front end with length-prefixed framing, covering publish, fetch, subscribe,
  commit, committed and auth (`c2d50c6`).
- `crc32` module: zero-dependency CRC-32 (`c2d50c6`).
- TLS for the TCP front end: `spawn_server_with`, `Client::connect_tls`, and `tls` module loaders
  for server and client configs, using rustls with the tpt-crypto provider. TLS 1.2 and 1.3 only.
  RSA keys are refused (`54cf229`).

### Security

- The TCP front end requires a pre-shared token as its first frame. The check is constant-time,
  the connection has a 5-second auth timeout, and `spawn_server` refuses tokens under 16 bytes
  (`9cb59c6`, finding S1).
- TLS wrapping for the TCP front end, which closes the plaintext path (`54cf229`, finding S2).
  The TLS provider is not audited, and the owner accepted that risk on 2026-12-16.

### Changed

- Concurrent publishers share one fsync (group commit). The log lock is not held across the sync,
  and readers and subscribers see only records below the durable point. This is a partial fix for
  finding S6 (`e57843e`).

### Fixed

- The TLS test fixtures were ignored by `.gitignore` and are now tracked (`49632d0`).

### Tests

- Randomised segment-damage tests in `tests/fuzz_segments.rs` (`165c2de`, `749941d`).
- Group-commit tests in `tests/group_commit.rs` (`e57843e`).
- TCP tests over TLS in `tests/net_tls.rs` (`54cf229`).

### Known issues

- Single node. There is no replication or failover.
- One fsync per batch remains on the publish path. A slow disk still limits total throughput
  (S6, still open).
