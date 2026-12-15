# Integration path: tpt-transport

**Status:** not started. The work is in the `tpt-transport` repository, which is not part of this
workspace. This page records the path, including the chosen transport. Nothing here has been run
against that repository.

## Goal (spec section 6 and todo phases 0.5 and 4)

`tpt-transport` becomes a downstream consumer of the verified stream. The PHP backend stops parsing
raw GPS and stops the high-frequency database writes. It receives clean, deduplicated updates
for the driver and passenger PWA map feeds.

## Transport

The spec mentioned NATS or Redis Streams. Those were replaced by the internal broker (todo decisions).
Consumers read `telemetry.validated` from `pyxis-broker`, using one of two modes:

- **Subscribe (streaming).** Open a TCP connection and send `SUBSCRIBE(topic, from_offset)`. The
  broker replays the backlog from `from_offset`, then pushes live messages. Each frame carries the
  offset and the original signed UTP text. See `pyxis_broker::net` for the frame layout.
- **Fetch (polling).** Send `FETCH(topic, from, max)` for batch reads, for example to catch up after
  an outage. Store the next offset with `COMMIT` and read it back with `COMMITTED`, so a restarted
  consumer resumes where it stopped.

`pyxis_broker::net` is Rust. The PHP backend needs a small client. The framing is simple: a 4-byte
big-endian length, then an opcode byte, then fields (see the module docs). Write it in PHP as a
straightforward socket client.

## Steps

1. **Consumer service.** Build a separate consumer service (todo Phase 4: "separate from the PHP
   backend"). It subscribes, decodes each UTP payload, and re-verifies the signature. Check the
   public key against the registry. Do not trust the topic alone.
2. **Commit offsets.** Commit only after the downstream write succeeds, so a crash replays messages
   rather than losing them. Consumers must tolerate duplicates, because the broker's delivery is at
   least once across restarts.
3. **Move the map feeds.** Point the driver and passenger PWA feeds at the new consumer's output.
4. **Retire PHP GPS parsing and high-frequency writes.** Only after the feed has run in parallel and
   matched the old output.
5. **Load test** the full chain (device, ingest, broker, consumer), at fleet scale. See
   [performance](../performance.md) for the loopback baseline. Phase 4 defines the targets.

## Things to watch

- The `qf_lra_passed` and `spoofing_risk_score` fields inside the payload are device claims. Ingest
  does not rewrite them (decision D5). Use topic membership as the acceptance signal.
- Ingest is plain WebSocket in Phase 0 (decision D10). Do not expose it beyond a private network
  until TLS is in place.
