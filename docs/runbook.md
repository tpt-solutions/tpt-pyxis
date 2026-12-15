# pyxis-ingest runbook

Covers the Phase 0/1 ingest service as it is in the repository. Not yet production-ready: TLS
(S2) is not implemented, so the service runs on a private network only. See
[security review](security-review.md).

## Start

```text
pyxis-ingest [--listen ADDR] [--broker DIR] [--registry FILE] [--dedup N]
```

| Flag | Default | Notes |
|---|---|---|
| `--listen` | `127.0.0.1:8443` | Plain WebSocket. Serves `/healthz` and `/metrics` on the same port. |
| `--broker` | `data/broker` | Directory for the durable log. Created if missing. |
| `--registry` | `devices.txt` | Enrolled device keys. Must not be writable by group or other users (Unix). |
| `--dedup` | `100000` | Recent `(device, timestamp)` pairs remembered for duplicate detection. |

Start-up order: open the registry (exit 2 on failure), open the broker (exit 1), restore state
from `telemetry.validated` (exit 1), bind the listener (exit 1), then serve. Start-up logs one
line: `restored state from N accepted records`.

Restart is safe. Duplicate detection and per-device motion checks are rebuilt from the accepted
log, so a restart does not reopen a replay or motion gap.

## Docker

```text
docker build -t pyxis-ingest .
docker volume create pyxis-registry
docker volume create pyxis-data

# Create the registry inside a named volume, owner-writable only. Do this as root in Linux, so
# the file's mode is the one the service sees.
docker run --rm --user root -v pyxis-registry:/etc/pyxis --entrypoint sh pyxis-ingest \
  -c 'touch /etc/pyxis/devices.txt && chmod 644 /etc/pyxis/devices.txt'

docker run -d --name pyxis-ingest \
  -p 127.0.0.1:8443:8443 \
  -v pyxis-data:/var/lib/pyxis/data \
  -v pyxis-registry:/etc/pyxis:ro \
  pyxis-ingest
```

Edit enrolments with a root shell in a helper container (`--user root`), then restart the service.

**Why a named volume and not a bind mount.** The registry check (S8) refuses a file writable by
group or others. Docker Desktop on Windows and macOS shows bind-mounted files as mode 777, so a
bind-mounted registry is always refused there. The check is not loosened for this. On a Linux
host, a bind mount with a 644 file works.

**Health check.** The service answers `/healthz` on 8443 from inside the container. A health
check is not set in the image; add one in the orchestrator, against `/healthz`.

**Smoke test (2026-12-16, Docker Desktop, Windows host).** The image built. The test ran it with
a 644 registry in a named volume: the service started as uid 10001, `/healthz` returned 200 and
`/metrics` responded. With a 666 registry it exited with code 2 and the S8 message. The Linux
workspace test suite passed inside `rust:1-bookworm` (134 tests), including the Unix registry
permission test.

## Enrol, rotate and revoke devices

The registry is a text file, one key per line:

```text
# device_id                              ed25519 public key (64 hex)   [revoked]
a1b2c3d4-0000-4000-8000-00000000abcd     d75a98...511a
```

- **Enrol:** add a line with the device's public key. Restart the service to load it. The file is
  read once at start-up.
- **Rotate:** add a second line with the new key for the same device. Both keys authenticate
  until the old one is revoked.
- **Revoke:** append `revoked` to the old key's line. Messages signed only by a revoked key are
  rejected with `REVOKED`, so the rejection is visible in the metrics.
- The same key listed twice for one device is an error and stops the service.

Device private keys never reach this service. Enrolment has no API yet (S8).

## Health and metrics

- `GET /healthz` returns `200 ok` while the process is serving. Use it for liveness.
- `GET /metrics` returns Prometheus-format counters: connections (active, refused, and so on)
  and verdict counts by reason code. It is unauthenticated (S7). Keep the port private.

## Rejection codes

A rejected message gets `{"status":"rejected","reason":"CODE"}`. Codes:

| Code | Meaning |
|---|---|
| `MALFORMED` | Not valid UTP JSON, or over the size limit. |
| `UNKNOWN_DEVICE` | Device not in the registry. |
| `REVOKED` | Signed only with a revoked key. |
| `BAD_SIGNATURE` | Signature does not verify with any active key. |
| `CLOCK_SKEW` | Timestamp more than 5 minutes from server time. Check the device clock (NTP). |
| `DUPLICATE` | Same device and timestamp already accepted. |
| `NON_FINITE`, `LAT_RANGE`, `LON_RANGE`, `ALT_RANGE` | Single-sample range checks. |
| `SPEED`, `ACCEL` | Single-sample speed or acceleration above the limit. |
| `TIME_NOT_INCREASING`, `TIMESTAMP_DELTA` | Timestamp order or gap from the device's last accepted sample. |
| `IMPLIED_SPEED`, `SPEED_CHANGE` | Motion from the last accepted sample is implausible. |
| `STORAGE` | The broker could not append. Safe to retry. |

A sustained rise in `CLOCK_SKEW` usually means devices without time sync. A rise in
`BAD_SIGNATURE` or `UNKNOWN_DEVICE` usually means a missing enrolment or a rotation that was
not finished.

## Data

- The broker log is in `--broker`. Every accepted record is fsynced before it is acknowledged
  (`FsyncPolicy::Always`). Retention is `KeepAll`, so the directory grows without limit. Set a
  disk alert and a retention or archive policy before production.
- Back up the broker directory and the registry file together. Revoked keys stay in the registry,
  so keep it under version control or in the backup.
- The log is `telemetry.validated`, the only topic. Consumers read it with the broker API, and
  the broker TCP front end needs its own token (S1). The ingest binary does not start that front end.

## Known gaps

- No TLS (S2). Do not expose the port to untrusted networks.
- `/metrics` and `/healthz` are unauthenticated (S7).
- Device key generation and storage are on the device side, and not started (Phase 1).
- Throughput is fsync-bound: about 2 000 msg/s with `fsync` on on the measured disk (see
  [performance](performance.md)). Group commit was tried and reverted.
- No structured logs. Start-up and errors go to stderr as plain lines.
