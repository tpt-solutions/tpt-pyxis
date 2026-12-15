# Performance: loopback load test

**What this measures.** One ingest process on one host, with simulated devices on loopback. Each
device opens a WebSocket and sends signed UTP payloads one at a time, waiting for each reply. A
payload is decoded, checked against the registry, has its Ed25519 signature verified, goes through
QF_LRA and dedup, and is appended to the broker with fsync as configured. Latency is the round trip
from the client's send to its reply.

**What it does not measure.** Network RTT, TLS (not implemented), device-side work, and
fleet-scale contention. Those need the Phase 4 full-chain test. Treat these numbers as a baseline for
this code on this machine, not as a capacity claim.

**Reproduce:**

```sh
cargo run --release -p pyxis-ingest --example loadgen -- --clients 16 --messages 1000 --fsync always
cargo run --release -p pyxis-ingest --example loadgen -- --clients 16 --messages 1000 --fsync never
```

**Environment (2026-12-15):** Windows 11 Pro, 20 logical CPUs (`nproc`), 16 GB RAM, NTFS, release
build, `rustc` 1.100.0. Broker in a temporary directory, on the same disk as the OS.

## Results

Every message was accepted in every run (0 rejected).

| fsync | clients x messages | throughput (msg/s) | p50 (µs) | p95 (µs) | p99 (µs) | max (µs) |
|---|---|---:|---:|---:|---:|---:|
| always | 1 x 2000 | 1 480 | 488 | 1 065 | 1 516 | 3 544 |
| always | 4 x 2000 | 2 204 | 1 417 | 3 288 | 4 985 | 15 493 |
| always | 16 x 1000 | 1 900 | 6 957 | 18 980 | 26 029 | 47 672 |
| always | 64 x 300 | 2 052 | 28 732 | 54 542 | 79 649 | 166 638 |
| never | 1 x 2000 | 2 852 | 174 | 272 | 343 | 1 647 |
| never | 16 x 1000 | 10 712 | 179 | 1 730 | 2 951 | 15 093 |

## Reading the numbers

- **`fsync` on every append is the limit.** With `fsync` on, throughput stays near 2 000 msg/s
  from 4 to 64 clients. Adding clients only raises latency. With `fsync` off, 16 clients reach about
  10 700 msg/s. The single-client gap (1 480 against 2 852 msg/s) implies an `fsync` costs about
  0.3 ms on this disk. That is inferred from the throughput difference, not measured directly.
- **Group commit (S6, 2026-12-16).** The broker appends under the log lock, releases it, and
  syncs on behalf of every record appended so far. Publishers wait for the sync that covers their
  record, then deliver in offset order. Readers and subscribers see only synced records. The
  pipeline now has a lock per device, so publishes from different devices reach the broker at
  the same time. Either change alone measured no gain: the pipeline's single lock let only one
  publish reach the broker at a time, so there was nothing to group. Together, seven alternating
  runs of 16 clients x 1000 messages with `fsync` on: the committed build averaged 1 784 msg/s
  (range 1 317 to 1 955), the new build 2 110 msg/s (range 1 772 to 2 472). The new build was
  faster in six of the seven pairs. The gain is about 18%, and it is still limited by one fsync
  per batch. Tests: concurrent publishes get contiguous offsets, a live subscriber sees every
  record once and in order, and acknowledged records survive a reopen.
- **An earlier group-commit attempt (2026-12-16) was reverted.** It put delivery in the sync's
  critical path, so publishers rarely overlapped: 4 633 fsyncs for 4 800 records. The current
  design delivers after the sync, in offset order, and does not hold the log lock across it.
- **Measurement noise.** The same commit measured 1 903 and then 3 822 msg/s with 16 clients,
  and 52 366 msg/s with `fsync` off on a run where the doc above recorded about 10 700. Treat
  single runs as indicative only. Compare changes with several runs back to back, on the same
  disk and load.
- **Targets.** The spec does not set a throughput or latency target. Maintainers should set one
  before the Phase 4 load test, and state whether it means `fsync` on or off. For durable ingest,
  the choice is between group commit (batching fsync across concurrent appends) and a weaker
  durability setting. Group commit is not implemented; see the attempt above.
