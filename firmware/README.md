# Firmware (not started)

Planned: a pure Rust `no_std` firmware target for the ESP32 hardware tracker, built on esp-hal and
embassy (see open question O1 in [todo.md](../todo.md)). It is scheduled for Phase 2.

## Planned scope

| Item | Plan |
|---|---|
| GNSS input | UART or SPI ingestion from a u-blox receiver, parsed with `pyxis-core::nmea` and the UBX frame parser (`pyxis-core::ubx`). |
| Telemetry format | The binary wire format is an open Phase 2 decision (Protobuf or MessagePack, custom encoder). The ingest service accepts the binary format alongside JSON. |
| Transport | An MQTT 3.1.1 client and an HTTP client, both written in-house, over cellular or Wi-Fi. |
| Signing | Ed25519 with a per-device key in flash or a secure element. |
| Verification | Hardware-in-the-loop tests on a real ESP32 and u-blox module. |

## Ready for it

`pyxis-core` already builds for `thumbv7em-none-eabihf`, with and without the `sign` feature, and
its parsers and maths need no allocator. Firmware can depend on it directly:

```sh
rustup target add thumbv7em-none-eabihf
cargo build -p pyxis-core --target thumbv7em-none-eabihf --features sign
```

CI checks both builds.

## Not yet decided

- The binary wire format (Protobuf or MessagePack).
- The ESP32 variant and the HAL version (O1).
- Where the per-device signing key is stored, and how it is provisioned at enrolment.

## Related

- [pyxis-core README](../crates/pyxis-core/README.md): the `no_std` library firmware will use.
- [todo.md](../todo.md): Phase 2 task list.
- [Replacement of the planned ESP32 node in tpt-ruc-nz](../docs/integration/tpt-ruc-nz.md).
