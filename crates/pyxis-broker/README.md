# pyxis-broker

The internal durable log of tpt-pyxis. It stores telemetry in append-only, CRC-checked segment
files on disk, delivers records to in-process and remote subscribers, and keeps a consumer offset
per subscriber so each one can resume where it left off.

It replaces NATS and Redis, which the project ruled out. It is deliberately small: one writer per
topic, a fixed wire protocol, and no clustering. A single ingest service writes `telemetry.validated`
and consumers read it.

> **Status:** Phase 0 and 1. The log, fan-out and TCP front end are built and tested. The TCP front
> end can run over TLS with the tpt-crypto provider, which is **not audited**. Run it on a private
> network unless the audit is done (see [security review](../../docs/security-review.md), S2).
> Not published (`publish = false`).

## Contents

- [Components](#components)
- [Quick start](#quick-start)
- [On-disk format](#on-disk-format)
- [Durability and fsync](#durability-and-fsync)
- [Recovery](#recovery)
- [Retention](#retention)
- [Fan-out and backpressure](#fan-out-and-backpressure)
- [TCP protocol](#tcp-protocol)
- [TLS](#tls)
- [Configuration](#configuration)
- [Testing](#testing)
- [Limitations](#limitations)
- [Licence](#licence)

## Components

| Module | Contents |
|---|---|
| `log` | `Log`: one topic's append-only segments. `append`, `read`, `commit`, `committed`, `flush`, retention and recovery. `LogConfig`, `FsyncPolicy`, `Retention`. |
| `broker` | `Broker`: a directory of named topics. `publish`, `read`, `subscribe`, `commit`, `committed`, `end_offset`, `flush`. `Subscription` with a bounded queue. |
| `net` | TCP server (`spawn_server`, `spawn_server_with`) and client (`Client`, `Subscriber`). Length-prefixed framing and a token handshake. |
| `tls` | `load_server_config`, `load_client_config`. Loads PEM certificates and keys into rustls configs with the tpt-crypto provider. |
| `crc32` | Zero-dependency CRC-32 (IEEE 802.3), used for record checksums. |

`BrokerError` has variants for I/O failure, an invalid topic or consumer name, an offset that
retention has removed (`Expired`), damage in a segment other than a torn tail (`Corrupt`), an
oversized payload (`TooLarge`), and a disconnected subscription.

Topic and consumer names are validated by `validate_topic` and `validate_consumer`.

## Quick start

```rust
use pyxis_broker::broker::Broker;
use pyxis_broker::log::{FsyncPolicy, LogConfig, Retention};

fn main() -> Result<(), pyxis_broker::BrokerError> {
    let cfg = LogConfig {
        segment_max_bytes: 64 * 1024 * 1024,
        fsync: FsyncPolicy::Always,
        retention: Retention::MaxSegments(16),
    };
    let broker = Broker::open(std::path::Path::new("data/broker"), cfg)?;

    let offset = broker.publish("telemetry.validated", b"{\"device_id\":\"dev-1\"}")?;
    println!("stored at offset {offset}");

    let batch = broker.read("telemetry.validated", 0, 100)?;
    for msg in batch {
        println!("{}: {} bytes", msg.offset, msg.payload.len());
    }

    broker.commit("telemetry.validated", "tpt-transport", offset)?;
    Ok(())
}
```

`LogConfig::default()` uses 64 MiB segments, `FsyncPolicy::Always` and `Retention::KeepAll`.

## On-disk format

Each topic is a directory of segment files:

```text
<broker root>/<topic>/<base offset, 20 digits>.seg
```

A record is:

```text
[len: u32 LE][crc32: u32 LE][payload]
```

The CRC covers the length bytes and the payload. Offsets are record indices starting at 0. They are
not stored in the file: a record's offset is its segment's base offset plus its position in the
segment. Records are limited to `MAX_RECORD_LEN` (16 MiB). Consumer offsets are kept separately
per topic.

## Durability and fsync

`FsyncPolicy` sets when data is flushed to disk:

| Policy | Behaviour | Use it when |
|---|---|---|
| `Always` (default) | A publish returns only after an fsync covers its record. | Telemetry must survive a power cut. |
| `EveryN(n)` | fsync after every `n` appends. | Losing up to `n - 1` records is acceptable. |
| `Never` | fsync only when a segment rolls or `flush` is called. | Testing, or data that can be re-derived. |

Under `Always`, concurrent publishers share fsyncs (group commit). The log lock is not held across
the sync, so one fsync can cover every record appended so far. Readers and subscribers see only
records below the durable point, so nothing is delivered before it is on disk. The ingest pipeline
locks per device, so a slow disk does not block other devices' checks.

## Recovery

On open, the last segment is scanned. A torn or corrupt tail (a truncated record, or a CRC mismatch)
is cut off, and the file is truncated to the last valid record. This is the only damage that is
repaired, because a crash can only tear the segment being written.

Damage in any earlier segment is an error (`BrokerError::Corrupt`), and `Log::open` fails for that
topic. The error reports the segment's base offset and the byte position. Repairing such damage is
a manual step.

## Retention

`Retention::KeepAll` keeps every segment. `Retention::MaxSegments(n)` keeps at most `n` segments,
the active one included, and deletes older ones when a new segment rolls. A consumer that asks for an
offset in a deleted segment gets `BrokerError::Expired { earliest }`, and must move to `earliest`.

## Fan-out and backpressure

`Broker::subscribe` returns a `Subscription` with a bounded queue. Publishing appends to the log,
then delivers the message to every subscriber's queue. Every subscriber sees offsets in increasing
order.

When a queue is full, the publisher blocks. A slow subscriber therefore slows the whole topic
rather than losing messages. This is the intended trade-off: a telemetry consumer that silently
drops data is worse than one that applies backpressure.

## TCP protocol

`net` runs a length-prefixed binary protocol over TCP:

```text
frame: [len: u32 BE][body]          len is checked against max_frame before allocation
request body:  [opcode u8][fields]  strings are [len: u8][utf-8]; integers are big-endian
```

| Opcode | Name | Fields | Success response |
|---|---|---|---|
| `0x01` | PUBLISH | topic, payload (rest of frame) | `0x80` + offset (u64) |
| `0x02` | FETCH | topic, from (u64), max (u32) | `0x81` + count (u32) + `{offset u64, len u32, bytes}`* |
| `0x03` | SUBSCRIBE | topic, from (u64) | `0x82` messages streamed until disconnect |
| `0x04` | COMMIT | topic, consumer, offset (u64) | `0x80` |
| `0x05` | COMMITTED | topic, consumer | `0x80`, a presence byte (1 or 0), then the offset (u64, zero when absent) |
| `0x06` | AUTH | token | `0x80` |

Errors return `0xFF` followed by a code:

| Code | Meaning |
|---|---|
| 1 | Invalid topic or consumer name |
| 2 | Offset expired by retention |
| 3 | Payload too large |
| 4 | Internal error (I/O or corruption) |
| 5 | Protocol error, including a refused token |

**Authentication.** The first frame on every connection must be `AUTH` with the pre-shared token.
The check is constant-time, and the connection is closed if no valid token arrives within
`AUTH_TIMEOUT` (5 seconds). `spawn_server` refuses a token shorter than `MIN_TOKEN_LEN` (16 bytes).
Without this, anyone who could reach the port could publish to `telemetry.validated` and skip the
ingest validation (security finding S1, fixed).

**Limits.** `ServerConfig` sets `max_frame`, `max_connections` (further connections get an error
frame) and `subscription_queue` (the queue depth above). The server runs one thread per connection.

## TLS

`spawn_server_with` takes an optional `Arc<TlsServerConfig>`. When it is `Some`, every connection
is wrapped in TLS 1.2 or 1.3 using rustls with the tpt-crypto provider from
`tpt-crypto-rustls`. Clients call `Client::connect_tls(addr, server_name, client_config, token)`, where
`client_config` comes from `load_client_config`.

- The server key must be PKCS#8 Ed25519, P-256 or P-384. An RSA key is refused at load time,
  because tpt-crypto cannot sign with RSA.
- Only TLS 1.2 and 1.3 are offered.
- **Unaudited.** Neither tpt-crypto nor tpt-crypto-rustls has had an external audit. The owner
  accepted that risk on 2026-12-16, and it is recorded in the [security review](../../docs/security-review.md).

Test certificates for `localhost` are in `tests/fixtures`. They are not secrets and must never be
used outside tests (see [its README](tests/fixtures/README.md)).

## Configuration

| Setting | Where | Default | Meaning |
|---|---|---|---|
| `segment_max_bytes` | `LogConfig` | 64 MiB | Roll to a new segment when the active one would exceed this. |
| `fsync` | `LogConfig` | `Always` | Durability policy, see above. |
| `retention` | `LogConfig` | `KeepAll` | Segment retention, see above. |
| `max_frame` | `ServerConfig` | set by caller | Largest accepted frame. |
| `max_connections` | `ServerConfig` | set by caller | Simultaneous connections. |
| `subscription_queue` | `ServerConfig` | set by caller | Queue depth per subscription. |
| token | `spawn_server` argument | required | At least 16 bytes. |

`pyxis-ingest` runs the broker and sets these from its own flags. See [its runbook](../../docs/runbook.md).

## Testing

```sh
cargo test -p pyxis-broker --all-features
```

The tests cover:

- append, read and replay across segment rolls (`tests/log_and_broker.rs`);
- crash recovery from a truncated segment and a partial write;
- randomised damage to segment files, which must never panic (`tests/fuzz_segments.rs`);
- group commit: concurrent publishers share fsyncs and see only durable records (`tests/group_commit.rs`);
- the plain TCP protocol, including auth and limits (`tests/net.rs`);
- the TLS front end (`tests/net_tls.rs`).

## Limitations

- **Single node.** No replication, no clustering and no automatic failover. A disk failure loses
  the data on that disk.
- **Thread per connection.** The TCP front end uses std threads, not async I/O.
- **Unaudited TLS.** See above.
- **No hot repair.** Corruption in an old segment stops the topic. There is no tool for salvaging it.
- **One fsync per batch remains on the publish path.** A slow disk still limits total throughput.
  Moving the fsync off the publish path is the planned fix (security finding S6).
- **Consumer offsets are stored by the broker.** There is no access control between consumers.

## Licence

Dual-licensed under [MIT](../../LICENSE-MIT) OR [Apache-2.0](../../LICENSE-APACHE), as the
workspace is. Copyright (c) 2026 TPT Solutions. The TLS dependencies are covered by the
inbound policy in the [workspace README](../../README.md).

See [CHANGELOG.md](CHANGELOG.md) for changes to this crate.
