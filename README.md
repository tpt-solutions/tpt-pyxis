# tpt-pyxis

Device-agnostic spatial telemetry framework from TPT Solutions. It ingests GNSS and IMU
data from hardware trackers and mobile devices, validates it with QF_LRA constraints,
checks it for spoofing, signs it, and publishes a verified telemetry stream.

**Status:** Phase 0 (design and foundation). See [docs/phase0-review.md](docs/phase0-review.md)
for what is done and what is not.

## Licence

Dual-licensed under [MIT](LICENSE-MIT) OR [Apache-2.0](LICENSE-APACHE) (outbound).

**Inbound dependency policy:** MIT, BSD-2-Clause, BSD-3-Clause, Zlib, Unicode-DFS-2016,
Unlicense, Unicode-3.0 (O5), ISC (TLS path), or zero-dependency crates only. No Apache-2.0-only code, dependencies or
infrastructure. Dual `MIT OR Apache-2.0` crates are accepted under the MIT clause only.
Enforced by `cargo deny` (see [deny.toml](deny.toml) and [docs/licensing.md](docs/licensing.md)).

## Layout

| Path | Contents |
|---|---|
| `crates/pyxis-core` | `no_std` core: NMEA and UBX parsing, geodesy, Kalman filters, spoofing score, QF_LRA checks, UTP codec, Ed25519 (`sign` feature), C ABI (`ffi` feature) |
| `crates/pyxis-testkit` | Zero-dependency property-test runner (xorshift PRNG, shrinking) |
| `crates/pyxis-broker` | Internal durable log: CRC-32 segments, crash recovery, retention, consumer offsets, fan-out, TCP front end |
| `crates/pyxis-ingest` | WebSocket (RFC 6455) ingest service and validation pipeline; `loadgen` example |
| `mobile/include/pyxis.h` | Hand-written C ABI header for the mobile SDK |
| `mobile/android`, `mobile/ios`, `firmware/` | Not started (see the todo) |
| `docs/` | Licensing record, decisions, performance, integration paths, Phase 0 review |

## Build and test

```sh
cargo test --workspace --all-features
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo fmt --all -- --check
cargo deny check
rustup target add thumbv7em-none-eabihf
cargo build -p pyxis-core --target thumbv7em-none-eabihf --features sign
```

Run the ingest service:

```sh
cargo run -p pyxis-ingest -- --listen 127.0.0.1:8443 --broker data/broker --registry devices.txt
```

**Transport security:** the ingest service speaks plain WebSocket. TLS is not implemented
yet (it depends on the Phase 1 audit). Bind to loopback or a private network only.

## Other documents

- [spec.txt](spec.txt): design specification
- [todo.md](todo.md): phased task list and open questions
- [docs/decisions/phase0.md](docs/decisions/phase0.md): decisions made in Phase 0
