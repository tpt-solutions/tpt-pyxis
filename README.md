# tpt-pyxis

Device-agnostic spatial telemetry framework from TPT Solutions. It ingests GNSS and IMU data from
hardware trackers and mobile devices, checks each sample for physical plausibility and spoofing
risk, verifies its signature, and publishes a verified telemetry stream for downstream services.

Pyxis is written in Rust. It uses no async runtime and no third-party test or serialisation
framework, and it keeps its dependency list short. Each dependency is checked against the
project's licence policy.

**Status:** Phase 0 (design and foundation), with parts of Phase 1 in place. The core, broker and
ingest service run and are tested. Mobile SDKs and firmware have not started. Phase 0 exit is
gated on the open items in [docs/phase0-review.md](docs/phase0-review.md). For the full task list
see [todo.md](todo.md).

## Contents

- [Components](#components)
- [Data flow](#data-flow)
- [Quick start](#quick-start)
- [Build and test](#build-and-test)
- [Running the ingest service](#running-the-ingest-service)
- [Transport security](#transport-security)
- [Repository layout](#repository-layout)
- [Documentation](#documentation)
- [Licence](#licence)

## Components

Each crate has its own README with its API, operating notes and limitations, and its own
changelog.

| Crate | Summary | Docs |
|---|---|---|
| `pyxis-core` | `no_std` core: NMEA and UBX parsing, geodesy, Kalman filters, spoofing score, QF_LRA checks, UTP codec, Ed25519 signing (`sign`), C ABI (`ffi`). | [README](crates/pyxis-core/README.md) · [changelog](crates/pyxis-core/CHANGELOG.md) |
| `pyxis-ingest` | WebSocket (RFC 6455) ingest service: signature and motion checks, deduplication, TLS, and publishing to `telemetry.validated`. Includes a `loadgen` example. | [README](crates/pyxis-ingest/README.md) · [changelog](crates/pyxis-ingest/CHANGELOG.md) |
| `pyxis-broker` | Internal durable log: CRC-32 segments, crash recovery, retention, consumer offsets, fan-out, and a TCP front end with token auth and optional TLS. | [README](crates/pyxis-broker/README.md) · [changelog](crates/pyxis-broker/CHANGELOG.md) |
| `pyxis-compress` | Zero-dependency LZ77 compression for offline buffers, with CRC-32 and bounded decoding. | [README](crates/pyxis-compress/README.md) · [changelog](crates/pyxis-compress/CHANGELOG.md) |
| `pyxis-testkit` | Zero-dependency property-test runner: xorshift PRNG and shrinking. Used as a dev-dependency. | [README](crates/pyxis-testkit/README.md) · [changelog](crates/pyxis-testkit/CHANGELOG.md) |

## Data flow

```text
GNSS / IMU source ──► UTP JSON, signed with the device key
        │
        ▼  WebSocket over TLS
pyxis-ingest ──► enrolment ─► signature ─► clock skew ─► dedup ─► QF_LRA ─► publish
        │                                                                     │
        │                                              pyxis-broker            ▼
        │                                              telemetry.validated  (log, fan-out)
        ▼                                                                     │
/healthz, /metrics                                                  consumers (tpt-transport)
```

Only messages that pass every check reach `telemetry.validated`. A consumer does not need to
re-validate them. Device-reported claims such as `qf_lra_passed` and `spoofing_risk_score` are
signed but not trusted (decision D5).

## Quick start

Run the core tests and the ingest service locally:

```sh
cargo test --workspace --all-features
cargo run -p pyxis-ingest -- --plain --listen 127.0.0.1:8443 --broker data/broker --registry devices.txt
```

`--plain` runs without TLS and is only for local development. The next section covers TLS.

## Build and test

```sh
cargo test --workspace --all-features
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo fmt --all -- --check
cargo deny check
rustup target add thumbv7em-none-eabihf
cargo build -p pyxis-core --target thumbv7em-none-eabihf --features sign
```

The minimum supported Rust version is 1.84 (see `rust-version` in the workspace `Cargo.toml`).
The CI workflow in `.github/workflows/ci.yml` runs these checks.

`cargo deny check` enforces the licence policy. The licence check failed on `unicode-ident`
(Unicode-3.0) until decision O5 in [todo.md](todo.md) added Unicode-3.0 to the allow list on
2026-12-16. Run `cargo deny check` to confirm it is green on your machine.

## Running the ingest service

The service serves WebSocket, `/healthz` and `/metrics` on one port:

```sh
pyxis-ingest --cert cert.pem --key key.pk8 --listen 0.0.0.0:8443 \
             --broker /var/lib/pyxis/data/broker --registry /etc/pyxis/devices.txt
```

- Without `--cert` and `--key` it refuses to start, unless `--plain` is given.
- The registry file lists enrolled device public keys. It must not be writable by group or other
  users on Unix (S8).
- Flags and their defaults are in the [ingest README](crates/pyxis-ingest/README.md#running-it).
- Start-up, restart behaviour and exit codes are in the [runbook](docs/runbook.md).

A Dockerfile at the repository root builds the ingest image. See the runbook for its use.

## Transport security

- **TLS is available** on the ingest WebSocket and the broker TCP front end. It uses TLS 1.2 and
  1.3 through `rustls`, with the `tpt-crypto` provider from `tpt-crypto-rustls`, pinned by git
  revision.
- **The TLS provider is not audited.** Neither `tpt-crypto` nor `tpt-crypto-rustls` has had an
  external review. The owner accepted this risk on 2026-12-16, and it is recorded in the
  [security review](docs/security-review.md) (S2). Until the audit is done, run the services on a
  private network.
- **The broker TCP front end requires a pre-shared token** on connect (S1), and the ingest service
  verifies every device signature before publishing.
- **Health and metrics endpoints are unauthenticated** (S7). They reveal volumes, not secrets.

## Repository layout

| Path | Contents |
|---|---|
| `crates/pyxis-core` | `no_std` core. See the [crate README](crates/pyxis-core/README.md). |
| `crates/pyxis-testkit` | Zero-dependency property-test runner. |
| `crates/pyxis-broker` | Internal durable log with fan-out and a TCP front end. |
| `crates/pyxis-ingest` | WebSocket ingest service and validation pipeline, with the `loadgen` example. |
| `crates/pyxis-compress` | Zero-dependency LZ77 for offline buffers. |
| `mobile/include/pyxis.h` | Hand-written C ABI header for the mobile SDKs. A test checks it against the Rust symbols. |
| `mobile/android`, `mobile/ios` | Not started. See their READMEs. |
| `firmware/` | Not started. See its README. |
| `docs/` | Licensing record, decisions, performance, runbook, security review, integration paths, Phase 0 review. |
| `deny.toml` | Licence and source policy for `cargo deny`. |

## Documentation

- [spec.txt](spec.txt): design specification
- [todo.md](todo.md): phased task list and open questions
- [docs/phase0-review.md](docs/phase0-review.md): what Phase 0 delivered and what is still open
- [docs/decisions/phase0.md](docs/decisions/phase0.md): decisions made in Phase 0
- [docs/security-review.md](docs/security-review.md): findings S1 to S9 and their status
- [docs/runbook.md](docs/runbook.md): operating the ingest service
- [docs/performance.md](docs/performance.md): loopback load-test results and their limits
- [docs/licensing.md](docs/licensing.md): licence decisions and dependency record
- [docs/integration/](docs/integration/): integration paths for `tpt-ruc-nz` and `tpt-transport`

## Licence

Dual-licensed under [MIT](LICENSE-MIT) OR [Apache-2.0](LICENSE-APACHE) (outbound).

**Inbound dependency policy:** MIT, BSD-2-Clause, BSD-3-Clause, Zlib, Unicode-DFS-2016,
Unlicense, Unicode-3.0 (O5), ISC (TLS path), or zero-dependency crates only. No Apache-2.0-only
code, dependencies or infrastructure. Dual `MIT OR Apache-2.0` crates are accepted under the MIT
clause only. Enforced by `cargo deny` (see [deny.toml](deny.toml) and
[docs/licensing.md](docs/licensing.md)).
