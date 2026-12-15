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
- **The pipeline lock is not the bottleneck yet.** Throughput with `fsync` off scales with clients,
  so the single lock (decision D7) has headroom at this size. Note that the lock is held across
  the broker append, so with `fsync` on the pipeline already serialises publishes.
- **Group commit was tried and reverted (2026-12-16).** A leader/follower group sync with
  delivery kept in offset order did not batch: 16 threads publishing straight to the broker
  caused 4 633 fsyncs for 4 800 records, and only 180 publishers ever waited behind a sync in
  progress. The cause is the ordering rule. A publish cannot return until its predecessor has
  delivered, so each thread's next append waits behind a delivery, and syncs rarely overlap.
  Batching would need durability and delivery decoupled (a pending queue drained in order), and
  the pipeline would also need to release its lock before the append. The change was not worth
  that at this size, so it was reverted.
- **Per-device pipeline lock tried and reverted (2026-12-16, S6).** Each device got its own lock,
  held through the check and the publish, with the dedup window under a separate short lock. Run
  alternately, three times each, 16 clients x 1000 messages on the same machine: with `fsync` on,
  old 1 905, 1 108 and 1 201 msg/s against new 1 098, 1 243 and 1 397 msg/s. With `fsync` off, old
  8 842, 10 016 and 8 317 against new 9 117, 8 848 and 8 146. Neither difference is clear of the
  noise. The broker's log lock is held across the fsync, so the pipeline lock was not the limit.
  The change was reverted. It would only pay off after the broker stops holding its log lock
  across the fsync.
- **Measurement noise.** The same commit measured 1 903 and then 3 822 msg/s with 16 clients,
  and 52 366 msg/s with `fsync` off on a run where the doc above recorded about 10 700. Treat
  single runs as indicative only. Compare changes with several runs back to back, on the same
  disk and load.
- **Targets.** The spec does not set a throughput or latency target. Maintainers should set one
  before the Phase 4 load test, and state whether it means `fsync` on or off. For durable ingest,
  the choice is between group commit (batching fsync across concurrent appends) and a weaker
  durability setting. Group commit is not implemented; see the attempt above.
