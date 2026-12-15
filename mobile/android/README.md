# Android SDK (in progress)

A native SDK that runs `pyxis-core` on Android devices. It takes GNSS fixes, checks them against
the QF_LRA rules, and buffers the accepted ones in an offline log. It is Phase 0 item 0.3 in
[todo.md](../../todo.md).

## Status

| Piece | State | Verified by |
|---|---|---|
| JNI bridge (`native/pyxis_jni.c`) | Built for arm64-v8a, armeabi-v7a, x86, x86_64 (ABI 3). All four run the device checks. | Links with `-Werror`. On emulators: x86_64 (API 35, native), x86 (API 30, native), armeabi-v7a (API 30, translated), arm64-v8a (API 35, translated). No real ARM device has been run. |
| Java wrapper (`java/tpt/pyxis/Pyxis.java`) | Done | Host JVM and emulator |
| Validator (`java/tpt/pyxis/Validator.java`) | Done | Host JVM |
| Mock GNSS source (`java/tpt/pyxis/sensor/MockGnssSource.java`, `MockTrack.java`) | Done. Speed follows a 10 to 25 m/s profile. | Host JVM and emulator |
| Offline log (`java/tpt/pyxis/log/OfflineLog.java`) | Done. Same on-disk format as the broker. | Host JVM, cross-checked both ways against the broker's `log.rs`. Emulator. |
| Signed UTP payloads (`java/tpt/pyxis/sign/TelemetryPayload.java`) | Done. Canonical UTP, Ed25519 signed by pyxis-core over JNI. | Host JVM, Rust verifies a Java-signed payload, emulator |
| Foreground service (`java/tpt/pyxis/service/PyxisService.java`) | Done. Buffers signed UTP payloads. | Emulator: in foreground, logs, notification, buffers fixes |
| Battery exemption (`java/tpt/pyxis/service/BatteryExemption.java`) | Done: request flow, and a check that the exemption is granted. Doze notes below. | Emulator (API 35): forced deep idle, whitelist check (`scripts/doze-check.sh`). Not on a real device. |
| Demo app (`test/device/`) | Done, test only | Emulator |
| Gradle module (`settings.gradle`, `sdk/`, `app/`) | Done. `./gradlew :app:assembleDebug` builds the APK; `:app:hostCheck` runs the host checks. The device scripts run the Gradle APK. | Gradle 8.10.2, AGP 8.6.1. Host (Windows) and emulator. |
| Mock IMU (`java/tpt/pyxis/sensor/MockImuSource.java`) | Done. One noise-free reading per second, fused into each fix. Real IMU bias and noise not modelled. | Host JVM. Emulator run passes; acceleration is checked on the host only. |
| Offline sync, compression, and retention | Not started. `pyxis-compress` is not wired in. | |
| Device key (`java/tpt/pyxis/sign/KeystoreSigner.java`) | Partly done. The Ed25519 seed is wrapped by an AES-GCM key in the Android Keystore. Enrolment is not done. | Host JVM and emulator. See the notes on the key design. |
| Enrolment stub (`java/tpt/pyxis/sign/Enrolment.java`) | Done as a stub. The service writes the registry line for an operator to copy into the ingest registry. No enrolment API. | Host JVM, the Rust registry loader reads the file (`pyxis-ingest` registry module, included directly), emulator |

## Layout

```
settings.gradle, build.gradle, gradle.properties, gradlew   Gradle build (dev tooling only)
sdk/build.gradle            the SDK as an Android library; Java from ../java, native per ABI
app/build.gradle            the on-device check app; sources and manifest from ../test
native/pyxis_jni.c          hand-written JNI bridge to mobile/include/pyxis.h
rust/                       Android static library: pyxis-core's C ABI plus a std panic handler
java/tpt/pyxis/             SDK code, Android platform API only (no AndroidX, no Kotlin)
  Pyxis.java                native method declarations, Sample, ABI check on load
  Validator.java            transition checks, one accepted fix as baseline
  sensor/MockGnssSource.java, MockImuSource.java, MockTrack.java
  log/OfflineLog.java       append-only buffer, broker-compatible segment format
  sign/                     signed UTP payloads, device key, enrolment request
  service/PyxisService.java foreground service, location type
  service/BatteryExemption.java
test/tpt/pyxis/             host checks (desktop JVM): PyxisHostCheck, log and sign checks
test/device/                demo app and on-device check activity (manifest, activities)
scripts/build-jni.sh        builds libpyxis_jni.so for one ABI (called by Gradle)
scripts/build-device-check.sh   builds the .so, dex and signed APK without Gradle
scripts/run-device-check.sh     installs the APK on a running emulator or device and asserts
scripts/doze-check.sh           Doze and battery-exemption checks on the same device
scripts/build-host-check.bat    builds the bridge as a Windows DLL for the host JVM check
build/                      build output of the scripts (gitignored)
```

`rust/` is its own crate, outside the main workspace. `pyxis-core` is `no_std`, so the Android
library needs std to supply the panic handler.

## Build and test

Needs: a JDK on `PATH` (`JAVA_HOME` for the Windows DLL build); `ANDROID_HOME` pointing at an SDK
with `platforms/android-35` and `build-tools/35.0.0`; `ANDROID_NDK_HOME` at NDK 27.x; Rust with
the Android targets (`rustup target add aarch64-linux-android x86_64-linux-android
armv7-linux-androideabi i686-linux-android`). The host DLL also needs the MSVC Build Tools.
The Gradle wrapper downloads Gradle 8.10.2 and AGP 8.6.1 on first use. The native step runs under
Git Bash, set by `pyxis.bash` in `gradle.properties` (the WSL `bash` cannot run the scripts).

```sh
# Gradle: the APK (app/build/outputs/apk/debug/app-debug.apk) with the x86_64 native library
./gradlew :app:assembleDebug

# Gradle: the host check on the desktop JVM (Windows: builds the DLL, then runs PyxisHostCheck)
./gradlew :app:hostCheck

# On a running emulator or device, with the Gradle APK (or leave PYXIS_APK unset for the script's own APK)
PYXIS_APK=app/build/outputs/apk/debug/app-debug.apk scripts/run-device-check.sh x86_64 15
PYXIS_APK=app/build/outputs/apk/debug/app-debug.apk scripts/doze-check.sh x86_64 30

# Without Gradle: the same APK built by the scripts, then the same device checks
scripts/build-device-check.sh x86_64
scripts/run-device-check.sh x86_64 15
scripts/doze-check.sh x86_64 30
```

ABIs for the native library are set by `pyxis.abis` in `gradle.properties` (x86_64 by default). To build one ABI on its own, clear `sdk/build/generated/jniLibs` and pass `-Ppyxis.abis=<abi>`: the APK then holds only that library, which is how the per-ABI runs below were made.

Device runs per ABI (each: `run-device-check.sh` and `doze-check.sh`, with `PYXIS_APK` set to that APK):

| ABI | Emulator image | Native or translated | Result |
|---|---|---|---|
| x86_64 | `system-images;android-35;google_apis_playstore;x86_64` | native | pass |
| arm64-v8a | same image | translated (x86 host) | pass |
| x86 | `system-images;android-30;google_apis;x86` | native | pass |
| armeabi-v7a | same API 30 x86 image | translated (x86 host) | pass |

The API 30 image is needed for x86 and armeabi-v7a: the API 35 image lists only x86_64 and arm64-v8a.
The API 30 AVD (`pyxis_x86`) needs the same `image.sysdir.1` absolute-path fix as `pyxis_test`. Real ARM hardware has not been tested.
The device scripts reinstall the app when the signing key differs, which clears its data.

Both checks print one PASS or FAIL line per check and exit non-zero on any failure. The device
script also prints a PASS or FAIL line for each of its own assertions.

- The bridge checks (`PyxisHostCheck`, run by `CheckActivity` on the device) cover the native
  bridge, the mock track through the validator, the offline log, and the signed UTP payloads
  (canonical form, signature verification, rejection of a changed fix, a different key, and an
  invalid device id).
- The service checks cover the foreground state, the logged summaries, the rejected injected
  fix, the buffered count, the notification, and the absence of fatal exceptions.

## Notes for running on a device

- **Location permission.** From Android 14, a location-type foreground service can only start
  when a location permission is granted. The demo asks for it. The mock source does not read
  location yet.
- **Battery exemption.** `BatteryExemption` opens the system request dialog. Google Play
  restricts `REQUEST_IGNORE_BATTERY_OPTIMIZATIONS`, so a store release may need another flow.
- **Stale dialogs in tests.** A battery dialog left on screen by an earlier run swallows a new
  launch of the demo. The script clears it first.
- **Offline log location.** The service writes to `files/telemetry` in the app's private
  storage. It keeps growing across runs; nothing trims it yet.
- **Package name.** `tpt.pyxis` and `tpt.pyxis.check` are placeholders.
- **Device key design (deviates from the todo).** The todo asks for keys held in the Android
  Keystore. The emulator (API 35) cannot hold an Ed25519 key there: a plain generator makes an
  EC P-256 key, the `NamedParameterSpec` path is refused, and `EdDSA` is not a provider.
  So the 32-byte Ed25519 seed is stored in `files/device-ed25519.seed.enc`, encrypted with an
  AES-256-GCM key that never leaves the Keystore (alias `pyxis.device.wrap.v1`). Each signature
  unseals the seed, signs in pyxis-core over JNI, and wipes the copy. The private key is in app
  memory during each signature. Rooted devices and memory inspection are not covered. Keystore
  Ed25519 would remove this, and should replace it when the platform supports it. Accepted
  for now (owner decision, 2026-12-16).
- **Enrolment.** In Phase 0 the enrolment request is a file. The service writes `files/enrolment/enrolment-request.txt` at start-up, holding the registry line (device id and public key). An operator copies that line into the ingest registry (`devices.txt`). Nothing is sent to a server, and the device is trusted only after that copy. The enrolment API is Phase 0.4 work.
- **Minimum API.** `minSdk` is 24 (the AES-GCM wrapping key needs API 23+ and the service
  needs 24+ for the notification APIs in use). Accepted (owner decision, 2026-12-16).

## Doze and battery optimisation

What the platform does, from the Android developer page on Doze and App Standby (checked
2026-12-16):

- Doze applies when a device is unplugged, stationary, and its screen is off for a while. It
  suspends network access, ignores wake locks, and defers ordinary alarms and jobs to
  maintenance windows. Alarms set with `setAlarmClock()` still fire.
- App Standby defers background network for apps the user has not used recently. A process in
  the foreground, including a foreground service, is not treated as idle.
- The battery-optimisation exemption lets an app use the network and hold partial wake locks
  during Doze and App Standby. Ordinary `AlarmManager` alarms still do not fire for exempt apps.

What the SDK does about it:

- The telemetry loop is a thread that sleeps for one second. It uses no alarms, jobs, or
  WorkManager, and it runs inside a location foreground service. The foreground service is what
  keeps the loop running, so the exemption is not needed for sampling. It matters for network
  upload, which is Phase 1 and not built.
- `scripts/doze-check.sh` forces deep idle on the emulator and checks that the device enters
  it, that the service keeps logging summaries during it (5 in 30 seconds on the last run),
  that the app reports it is not exempt by default, and that it reports it is exempt once it is
  on the whitelist. The whitelist entry is removed on exit.

Not verified, and why it matters:

- **Real devices.** Only the x86_64 emulator at API 35 has been run. OEM battery managers add
  their own restrictions beyond stock Doze.
- **GNSS in Doze.** The Android page does not say whether location is limited in Doze. The
  emulator run uses the mock track, so it says nothing about a real receiver. A field test with
  a real GNSS receiver in deep idle is needed before relying on the service.
- **Google Play policy.** The same page says Google Play prohibits apps from asking for a direct
  exemption from Doze and App Standby unless the app's core function is adversely affected by
  them. Telemetry is not obviously one of those cases. `BatteryExemption` uses the direct
  request dialog, so a store release needs a decision first: justify the request, or send the
  user to the battery-optimisation settings screen instead.

## Constraints

- **Dependencies.** No Kotlin runtime, AndroidX, or third-party Android libraries, because
  they are Apache-2.0 (see the replacements table in [todo.md](../../todo.md)).
- **Build tools.** Gradle, the Android SDK and the NDK are development-only. They must not be
  packaged into any shipped artefact (open question O3). `build/` is gitignored and holds the
  APK, a debug keystore, and intermediate files.

## Related

- [iOS SDK](../ios/README.md): the same core, with a Swift wrapper.
- [pyxis-core README](../../crates/pyxis-core/README.md): the FFI feature and its ABI version.
- [pyxis-broker](../../crates/pyxis-broker/src/log.rs): the segment format that `OfflineLog` shares.
