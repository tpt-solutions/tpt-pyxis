# iOS SDK (not started)

Planned: a native SDK that runs the `pyxis-core` library on iPhone and iPad, collects GNSS and IMU
samples, signs them, and buffers them offline. It is part of Phase 0 item 0.3 in
[todo.md](../../todo.md).

## Planned scope

| Layer | Plan |
|---|---|
| Native bridge | A Swift wrapper that imports [`mobile/include/pyxis.h`](../include/pyxis.h) through a module map. |
| Background work | Background location and motion handling, with the required entitlements. |
| Sources | A mock GNSS and IMU source feeding `pyxis-core`, then the real Core Location and Core Motion sources. |
| Offline | A local append-only log for buffering, using the broker's log format where practical. Compression comes from `pyxis-compress`. |
| Keys | Per-device Ed25519 key generated and stored in the Keychain. Enrolment stub. |
| Output | Signed UTP JSON payloads, sent to the ingest service over TLS. |

## Constraints

- **Dependencies.** Apple platform frameworks only. No third-party Swift packages through SwiftPM
  (see the replacements table in [todo.md](../../todo.md)).
- **Build tools.** Xcode and the Rust toolchain are development-only. They must not be packaged into
  any shipped artefact (open question O3).

## Ready for it

- `pyxis-core` exposes a C ABI through its `ffi` feature.
- [`mobile/include/pyxis.h`](../include/pyxis.h) is the header. A test in `pyxis-core` checks it
  against the exported Rust symbols, so a mismatch fails CI.

## Not started

No Xcode project, no Swift code, and no simulator or device test exists yet. The items above are
open in todo.md under Phase 0.3.

## Related

- [Android SDK](../android/README.md): the same core, with a Java wrapper.
- [pyxis-core README](../../crates/pyxis-core/README.md): the FFI feature and its ABI version.
