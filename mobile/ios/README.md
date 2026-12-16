# iOS SDK (scaffolding, unverified)

A native SDK that runs `pyxis-core` on iPhone and iPad. It takes GNSS and IMU samples, checks them
against the QF_LRA rules, signs the accepted ones, and will buffer them offline. It is part of
Phase 0 item 0.3 in [todo.md](../../todo.md).

**Status: scaffolding only, and unverified.** The machine this was written on has no Xcode and no
Swift toolchain. The Rust library is built and checked for `aarch64-apple-ios`. Nothing in
`Sources/` or `Tests/` has been compiled or run, and no app has been run in a simulator or on a
device.

## Status

| Piece | State | Verified by |
|---|---|---|
| Rust shim (`rust/`) | Builds for `aarch64-apple-ios` (release, staticlib). All ABI functions from `pyxis.h` are present in the archive. | Built on Windows with the iOS target. Not linked into an app. |
| C module map (`Sources/CPyxis/module.modulemap`) | Written. Imports `pyxis.h`. | Not compiled. |
| Swift wrapper (`Sources/PyxisSDK/PyxisCore.swift`) | Written. Mirrors the C structs and every ABI call the SDK uses. | Not compiled. |
| Validator, mock track, mock GNSS and IMU | Written. Ports of the Android classes with the same behaviour. | Not compiled. Unit tests written, not run. |
| Device key (`DeviceKeyStore.swift`, `DeviceIdentity.swift`) | Written. Seed in the Keychain, `ThisDeviceOnly`. Signing through pyxis-core. | Not compiled. Keychain not exercised on a device. |
| Signed UTP payloads and enrolment file | Written, same format as Android. Device ids start `ios-`. | Not compiled. |
| xcframework (`scripts/build-ios-lib.sh`) | Written. Needs macOS. | Not run. |
| Offline log (`Sources/PyxisSDK/OfflineLog.swift`) | Written. Same segment format as Android and the broker. Torn-tail recovery and refusal of earlier damage. Unit tests written. | Not compiled. |
| Core Location and Core Motion sources | Not started. | |
| Background modes and entitlements | Not started. | |
| Xcode app and simulator test | Not started. | |

## Layout

```
Package.swift                       Swift package: binary target for the core, SDK, tests
Sources/CPyxis/module.modulemap     imports mobile/include/pyxis.h (copied into the xcframework)
Sources/PyxisSDK/
  PyxisCore.swift                   Sample, UtpDocument, and wrappers over the C ABI
  Validator.swift                   transition checks, one accepted fix as baseline
  MockTrack.swift                   the shared 30 s motion profile
  MockGnssSource.swift              GNSS fixes with injected jumps
  MockImuSource.swift               acceleration readings on the same time base
  DeviceKeyStore.swift              Ed25519 seed in the Keychain
  DeviceIdentity.swift              identity, TelemetryPayload, Enrolment
  OfflineLog.swift                  append-only log in the broker format
Tests/PyxisSDKTests/                XCTest, mirrors the Android host checks (including the log)
rust/                               iOS static library shim (outside the main workspace)
scripts/build-ios-lib.sh            macOS only: builds build/PyxisCore.xcframework
```

## Toolchain on Windows

A Swift 6.4.4 toolchain was installed with WinGet (`Swift.Toolchain`) for a Windows cross-check of the portable code. The install has no standard library for the Windows target (no `Swift.swiftmodule` under the toolchain or platform folders), so `swiftc` cannot compile anything yet. The cross-check program for the log is ready but has not run.

## How to build (on a Mac)

1. Install Xcode, then the Rust targets: `rustup target add aarch64-apple-ios aarch64-apple-ios-sim`.
2. `scripts/build-ios-lib.sh`: produces `build/PyxisCore.xcframework`.
3. `swift build` and `swift test` in `mobile/ios`, or open the package in Xcode and run the tests on
   a simulator.

Expect compile errors on the first run. The Swift code has never been compiled.

## Decisions taken in the scaffolding

- **Key storage differs from Android.** iOS Secure Enclave keys are P-256 only, so Ed25519 cannot
  live there. The seed is a Keychain item readable only while unlocked, and it is never restored to
  another device. Android needs an AES wrapping key because its Keystore cannot hold Ed25519 on the
  emulator. iOS does not need that layer.
- **Signing goes through pyxis-core**, as on Android, so both platforms share one implementation.
- **Device id prefix `ios-`**, and `device_type` `mobile_ios` (0), as in the UTP spec.

## Constraints

- **Dependencies.** Apple platform frameworks only: Foundation, Security, CryptoKit. No third-party
  Swift packages through SwiftPM (see the replacements table in [todo.md](../../todo.md)).
- **Build tools.** Xcode and the Rust toolchain are development-only. They must not be packaged into
  any shipped artefact (open question O3).

## Related

- [Android SDK](../android/README.md): the same core, with a Java wrapper.
- [pyxis-core README](../../crates/pyxis-core/README.md): the FFI feature and its ABI version.
- [pyxis.h](../include/pyxis.h): the C header the Swift wrapper imports.
