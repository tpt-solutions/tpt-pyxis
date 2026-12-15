# pyxis-ingest

The ingest service of tpt-pyxis. Devices send UTP telemetry over a WebSocket. The service checks
each message and publishes only the accepted ones to the `telemetry.validated` topic on the
internal broker. Downstream consumers read that topic and never see unverified data.

Each message passes these checks in order, and the first failure rejects it:

1. size and syntax (UTP decode);
2. the device is enrolled;
3. the Ed25519 signature verifies against an enrolled, non-revoked key (`verify_strict`);
4. the timestamp is within ±5 minutes of server time;
5. the `(device_id, timestamp)` pair is not a duplicate within the dedup window;
6. the QF_LRA physical constraints hold for the sample, and for the transition from the device's last accepted sample;
7. publish the original text to `telemetry.validated`.

> **Status:** Phase 0 and 1. Built and tested. TLS is available but its provider is **not
> audited**. Run the service on a private network unless the audit is done (see the
> [security review](../../docs/security-review.md), S2, and the [runbook](../../docs/runbook.md)).
> Not published (`publish = false`).

## Contents

- [Architecture](#architecture)
- [Running it](#running-it)
- [Protocol](#protocol)
- [Device registry](#device-registry)
- [Validation](#validation)
- [Operational endpoints](#operational-endpoints)
- [Connection limits](#connection-limits)
- [TLS](#tls)
- [Docker](#docker)
- [Library use](#library-use)
- [Load generator](#load-generator)
- [Testing](#testing)
- [Limitations](#limitations)
- [Licence](#licence)

## Architecture

```text
device ──WebSocket (TLS)──► server.rs ──► ws.rs (RFC 6455)
                                │
                                ▼
                         pipeline.rs ── registry.rs (enrolled keys)
                                │      └─ pyxis-core: utp, sign, qf_lra
                                ▼
                    broker: telemetry.validated  ──► consumers (for example tpt-transport)
```

| Module | Contents |
|---|---|
| `server` | Accept loop, per-connection threads, connection and address limits, request routing. `spawn`, `spawn_with`, `serve`, `serve_with`, `ServerConfig`, and the `Transport` trait (plain TCP or TLS). |
| `ws` | RFC 6455 server side: opening handshake, frame codec with masking, fragmentation, ping/pong, close. Text and binary messages. No `permessage-deflate`. |
| `sha1`, `base64` | Used only for the WebSocket handshake. Tested against the RFC 6455 and RFC 3174 vectors. |
| `registry` | Enrolled device public keys, with rotation and revocation, loaded from a text file. |
| `pipeline` | The validation sequence above. `Pipeline::new`, `process`, `recover_from`, `Verdict`, `Reject`. |
| `metrics` | Plain atomic counters and a Prometheus text renderer. |
| `tls` | Re-exports `pyxis_broker::tls::load_server_config`, so the broker and ingest share one loader. |

The crate uses `std::net` and one thread per connection, not an async runtime. This follows the
project's rule against tokio and tungstenite.

## Running it

```sh
pyxis-ingest --cert cert.pem --key key.pk8 \
             --listen 127.0.0.1:8443 --broker data/broker --registry devices.txt
```

The service refuses to start without TLS. For local development only, `--plain` serves plain
WebSocket instead. Bind it to loopback or a private network.

| Flag | Default | Meaning |
|---|---|---|
| `--cert`, `--key` | none | PEM certificate chain and PKCS#8 key (Ed25519, P-256 or P-384). Give both, or neither with `--plain`. |
| `--plain` | off | Serve without TLS. Cannot be combined with `--cert` or `--key`. |
| `--listen` | `127.0.0.1:8443` | Address for WebSocket, `/healthz` and `/metrics`. |
| `--broker` | `data/broker` | Directory for the durable log. Created if missing. |
| `--registry` | `devices.txt` | Enrolled device keys. Refused on Unix if group or other users can write it (S8). |
| `--dedup` | `100000` | Recent `(device, timestamp)` pairs remembered for duplicate detection. |
| `--idle-timeout` | `120` | Seconds of silence before a connection is dropped. At least 1. |
| `--max-per-address` | `8` | Simultaneous connections from one IP address. At least 1. |

Invalid flags, TLS errors and registry errors exit with status 2. Broker and listener failures
exit with status 1. The full start-up order and the restore message are in the
[runbook](../../docs/runbook.md).

## Protocol

**Transport.** A client opens a WebSocket with a standard RFC 6455 upgrade request on any path
other than `/healthz` and `/metrics`. Clients must mask their frames, as the RFC requires.

**Messages.** Each WebSocket text or binary message is one UTP JSON document in the fixed Phase 0
schema (spec section 4). Documents longer than 4096 bytes are rejected as `MALFORMED`.

**Replies.** The service answers each message with a JSON verdict. An accepted message is published
and reports its offset in `telemetry.validated`:

```json
{"status":"accepted","offset":1234}
```

A rejected message is not published. It reports one reason code from the table below:

```json
{"status":"rejected","reason":"MALFORMED"}
```

| Code | Meaning |
|---|---|
| `MALFORMED` | Syntax, size or schema error. |
| `UNKNOWN_DEVICE` | The device is not in the registry. |
| `REVOKED` | The signature verifies only against a revoked key. |
| `BAD_SIGNATURE` | The signature does not verify against any key. |
| `CLOCK_SKEW` | The timestamp is outside the ±5 minute window. |
| `DUPLICATE` | The same `(device, timestamp)` was already accepted. |
| QF_LRA codes | A physical constraint failed. The code names the constraint, for example `SPEED` or `IMPLIED_SPEED`. |
| `STORAGE` | The broker could not store an accepted message. |

**Limits.** Frames and reassembled messages are bounded by `max_frame` and `max_message`. A
request head is bounded by `max_handshake_bytes` and must arrive within `handshake_timeout`.

## Device registry

The registry is a text file loaded once at start-up. Each line is a device ID, a 64-hex-character
Ed25519 public key, and an optional `revoked` flag:

```text
# device_id                              ed25519 public key (64 hex chars)  [revoked]
a1b2c3d4-0000-4000-8000-00000000abcd     d75a98...511a
a1b2c3d4-0000-4000-8000-00000000abcd     9f2b10...03c4  revoked
```

- A device may have several keys. Adding a line with a new key **rotates** the device.
- A key marked `revoked` no longer authenticates the device. A message signed only by a revoked
  key is rejected as `REVOKED`.
- The file is read at start-up only. Restart the service after editing it.
- Only public keys are stored. Enrolment is a manual edit of this file. There is no enrolment API
  yet (security finding S8).

## Validation

**Signatures.** Signatures cover the canonical UTP encoding without the `signature` member, and
are verified with `verify_strict`. This rejects non-canonical and small-order encodings.

**Timestamps.** `DEFAULT_MAX_SKEW_MS` is five minutes. A message whose timestamp is further than
that from server time is rejected as `CLOCK_SKEW`. This closes replay of old messages after the
dedup window moves on (S3), and it limits far-future and far-past timestamps (S4).

**Duplicates.** The dedup window holds the last `--dedup` `(device, timestamp)` pairs. It is
rebuilt from the accepted log on start-up, so a restart does not reopen a replay gap.

**Motion.** QF_LRA is run on every sample, and on the transition from the device's last accepted
sample. The default bounds are in `pyxis_core::qf_lra::DEFAULT_LIMITS`: 90 m/s maximum speed,
25 m/s² maximum acceleration, 1 ms to 60 s between samples, and altitude from -500 m to 9000 m.

**Device claims.** `validation.qf_lra_passed` and `validation.spoofing_risk_score` in a payload
are signed device claims. The service does not trust them. Consumers must treat membership of
`telemetry.validated` as the proof of validation (decision D5, finding S9).

**Concurrency.** The pipeline locks per device, not globally. A slow broker write for one device
does not block another device's checks. One fsync may cover several concurrent publishes (see
`pyxis-broker`).

## Operational endpoints

The listener serves three things on one port, chosen by the request target:

| Path | Response |
|---|---|
| `/healthz` | `200 ok`. For liveness checks. |
| `/metrics` | Prometheus text format. |
| any other path with `Upgrade: websocket` | The ingest WebSocket. |

Metrics exposed:

| Name | Type | Labels | Meaning |
|---|---|---|---|
| `pyxis_messages_total` | counter | `result` (`accepted` or `rejected`), `code` | Verdicts by outcome. |
| `pyxis_connections_active` | gauge | none | Open connections. |
| `pyxis_connections_refused_total` | counter | none | Connections refused by a limit. |
| `pyxis_handshakes_failed_total` | counter | none | WebSocket handshakes that failed. |

`/healthz` and `/metrics` are unauthenticated (S7). They reveal volumes and rejection reasons,
but no secrets. Keep the listener on a private interface.

## Connection limits

`server::ServerConfig` holds the limits, and the binary sets most of them from its flags:

| Setting | Default | Protects against |
|---|---|---|
| `max_connections` | 64 | Connection exhaustion. Extra connections get HTTP 503. |
| `max_per_address` | 8 (`--max-per-address`) | One host holding all the slots (S5). Refusals are drained, so the 503 reaches the client. |
| `handshake_timeout` | set by caller | Slow-loris handshakes. |
| `idle_timeout` | 120 s (`--idle-timeout`) | Silent connections (S5). |
| `max_handshake_bytes` | set by caller | Oversized request heads. |
| `max_frame`, `max_message` | set by caller | Oversized frames and messages. |

If many devices share one NAT address, raise `--max-per-address`.

## TLS

With `--cert` and `--key`, every connection is wrapped in TLS 1.2 or 1.3 with rustls and the
tpt-crypto provider from `tpt-crypto-rustls`. Loading is shared with the broker, so the same key
rules apply: PKCS#8 Ed25519, P-256 or P-384. An RSA key is refused, because tpt-crypto cannot sign
with RSA.

- HSTS is sent on responses over TLS (one year).
- **Not audited.** tpt-crypto and tpt-crypto-rustls have had no external review. The owner accepted
  this on 2026-12-16 (S2).
- Certificate renewal is not automated.

## Docker

The image is built from the repository root. The TLS crates are fetched from git at their pinned
revisions, so no sibling checkout is needed:

```sh
docker build -t pyxis-ingest .
```

The image runs with TLS only. Mount the certificate chain and key under `/etc/pyxis-tls`, and the
registry at `/etc/pyxis/devices.txt`. The broker log is a volume at `/var/lib/pyxis/data`. The
[runbook](../../docs/runbook.md) has the commands and the health-check notes.

## Library use

The modules are public, so the pipeline can run in another process or in tests:

```rust
use std::sync::Arc;
use pyxis_broker::broker::Broker;
use pyxis_broker::log::LogConfig;
use pyxis_core::qf_lra::DEFAULT_LIMITS;
use pyxis_ingest::pipeline::Pipeline;
use pyxis_ingest::registry::Registry;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let broker = Arc::new(Broker::open(std::path::Path::new("data/broker"), LogConfig::default())?);
    let registry = Registry::load(std::path::Path::new("devices.txt"))?;
    let pipeline = Pipeline::new(registry, DEFAULT_LIMITS, Arc::clone(&broker), 100_000);

    // A real UTP document goes here. This placeholder is rejected as MALFORMED.
    let verdict = pipeline.process(r#"{"device_id":"dev-1"}"#);
    println!("{}", verdict.to_json());
    Ok(())
}
```

`Pipeline` is generic over a `Sink`, and the broker implements that trait. Tests use an in-memory
sink.

## Load generator

`examples/loadgen.rs` starts an ingest server in-process, with the broker in a temporary
directory, and runs simulated devices over loopback. It reports throughput and latency percentiles.

```sh
cargo run --release -p pyxis-ingest --example loadgen -- --clients 16 --messages 2000
```

The numbers measure one host over loopback. They exclude network round-trip time, TLS, and fleet-scale
contention. Read [docs/performance.md](../../docs/performance.md) before quoting them.

## Testing

```sh
cargo test -p pyxis-ingest --all-features
```

| Test file | Covers |
|---|---|
| `tests/e2e.rs` | The whole path: WebSocket in, verdict out, accepted message on the broker. |
| `tests/operations.rs` | Operational behaviour: endpoints, connection limits and timeouts. |
| `tests/recovery.rs` | Restart: dedup and motion state rebuilt from the accepted log. |
| `tests/tls.rs` | TLS listener, with the test certificate for `localhost`. |
| `tests/fuzz_ws.rs` | Randomised WebSocket input, which must never panic. |

The unit tests include the RFC 6455 handshake and the RFC 3174 and RFC 4648 test vectors for
SHA-1 and Base64, and the pipeline's check order.

Test certificates in `tests/fixtures` are not secrets. They must never be used outside tests.

## Limitations

- **Plain or unaudited TLS.** See [TLS](#tls). Use a private network.
- **Phase 0 wire format only.** JSON. Binary encoding is a Phase 2 item.
- **No enrolment API.** Keys are added by editing the registry file.
- **Single process.** One ingest process writes the broker. There is no horizontal scaling.
- **Thread per connection.** Fine at the tested scale, but it limits concurrent devices to
  `max_connections`.
- **No `permessage-deflate`.** WebSocket extensions are not negotiated.
- **Not tested with real devices.** The load test uses simulated clients on loopback.

## Licence

Dual-licensed under [MIT](../../LICENSE-MIT) OR [Apache-2.0](../../LICENSE-APACHE), as the
workspace is. Copyright (c) 2026 TPT Solutions.

See [CHANGELOG.md](CHANGELOG.md) for changes to this crate.
