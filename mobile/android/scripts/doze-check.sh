#!/usr/bin/env bash
# Copyright (c) 2026 TPT Solutions
# SPDX-License-Identifier: MIT OR Apache-2.0
#
# Checks the telemetry service against Doze on the running emulator or device, using the
# device-check APK. It forces deep idle with dumpsys deviceidle and checks:
#   1. the app reports it is not battery-exempt by default;
#   2. the device really enters deep idle;
#   3. the foreground service keeps sampling during deep idle (summaries keep appearing);
#   4. after the app is added to the device's battery-optimisation whitelist, it reports it is
#      exempt, and the whitelist entry is removed again at the end.
# Idle is always lifted on exit, even on failure. Exits non-zero on any failure.
#
# This is an emulator or device test, not a power measurement. GNSS behaviour in Doze is not
# covered by the page this check follows; the run shows what this device does.
#
# Usage: scripts/doze-check.sh [abi] [idle_seconds]   (defaults: x86_64, 30)
set -uo pipefail

ABI="${1:-x86_64}"
IDLE_SECONDS="${2:-30}"
HERE="$(cd "$(dirname "$0")/.." && pwd)"
SDK="${ANDROID_HOME:?set ANDROID_HOME to the SDK root}"
ADB="$SDK/platform-tools/adb.exe"
APK="${PYXIS_APK:-$HERE/build/device/$ABI/pyxis-check.apk}"
PKG=tpt.pyxis.check
FAILS=0

pass() { echo "PASS  $1"; }
fail() { echo "FAIL  $1"; FAILS=$((FAILS + 1)); }
cleanup() {
    "$ADB" shell dumpsys deviceidle unforce >/dev/null 2>&1
    "$ADB" shell dumpsys deviceidle whitelist -"$PKG" >/dev/null 2>&1
}
trap cleanup EXIT

[ -f "$APK" ] || { echo "no APK at $APK; run scripts/build-device-check.sh $ABI first" >&2; exit 2; }

"$ADB" wait-for-device
install_apk() {
    "$ADB" install -r "$APK" 2>&1 | tr -d "\r" | grep -q "^Success" && return 0
    # A different signing key (the build-device-check.sh key, or Gradle's debug key) cannot update
    # the installed app in place. Reinstall, which clears its data.
    "$ADB" uninstall "$PKG" >/dev/null 2>&1
    "$ADB" install "$APK" 2>&1 | tr -d "\r" | grep -q "^Success"
}
install_apk && pass "install" || fail "install"
"$ADB" shell pm grant "$PKG" android.permission.ACCESS_FINE_LOCATION
"$ADB" shell pm grant "$PKG" android.permission.POST_NOTIFICATIONS >/dev/null 2>&1 || true   # not a permission before API 33

# Start from a known state: not exempt, not idle.
cleanup
"$ADB" shell am force-stop com.android.settings
"$ADB" shell am force-stop "$PKG"
"$ADB" shell input keyevent KEYCODE_HOME
sleep 2

count_summaries() {
    "$ADB" logcat -d -s PyxisService:V | tr -d '\r' | grep -c "sample [0-9]*: accepted"
}

echo "== not exempt, awake"
"$ADB" logcat -c
"$ADB" shell am start -W -n "$PKG/tpt.pyxis.demo.DemoActivity" >/dev/null
for _ in $(seq 1 45); do [ "$(count_summaries)" -ge 1 ] && break; sleep 2; done
AWAKE=$(count_summaries)
[ "$AWAKE" -ge 1 ] && pass "service logs summaries while awake ($AWAKE)" || fail "service logs summaries while awake (got $AWAKE)"
"$ADB" logcat -d -s PyxisDemo:I | tr -d "\r" | grep -q "battery exempt: false" \
    && pass "app reports it is not battery-exempt by default" \
    || fail "app reports it is not battery-exempt by default"

echo "== deep idle (forced)"
"$ADB" shell dumpsys deviceidle force-idle deep >/dev/null
sleep 2
STATE="$("$ADB" shell dumpsys deviceidle get deep | tr -d '\r')"
echo "$STATE" | grep -q "IDLE" && pass "device is in deep idle ($STATE)" || fail "device is in deep idle (got: $STATE)"
BEFORE=$(count_summaries)
sleep "$IDLE_SECONDS"
DURING=$(( $(count_summaries) - BEFORE ))
[ "$DURING" -ge 2 ] && pass "service keeps logging summaries in deep idle ($DURING in ${IDLE_SECONDS}s)" \
    || fail "service keeps logging summaries in deep idle (got $DURING in ${IDLE_SECONDS}s)"
"$ADB" shell dumpsys deviceidle unforce >/dev/null
sleep 2

echo "== exempt via the whitelist"
"$ADB" shell dumpsys deviceidle whitelist +"$PKG" | tr -d '\r' | grep -q "Added" \
    && pass "app added to the battery-optimisation whitelist" \
    || fail "app added to the battery-optimisation whitelist"
"$ADB" logcat -c
# The first launch left the battery dialog on top; clear it so this launch reaches the app.
"$ADB" shell am force-stop com.android.settings
"$ADB" shell am force-stop "$PKG"
"$ADB" shell input keyevent KEYCODE_HOME
sleep 2
"$ADB" shell am start -W -n "$PKG/tpt.pyxis.demo.DemoActivity" >/dev/null
sleep 4
"$ADB" logcat -d -s PyxisDemo:I | tr -d '\r' | grep -q "battery exempt: true" \
    && pass "app reports it is battery-exempt once whitelisted" \
    || fail "app reports it is battery-exempt once whitelisted"

CRASHES="$("$ADB" logcat -d | tr -d '\r' | grep -c "FATAL EXCEPTION")"
[ "$CRASHES" -eq 0 ] && pass "no fatal exceptions" || fail "no fatal exceptions (got $CRASHES)"

"$ADB" shell am force-stop "$PKG"
echo
if [ "$FAILS" -eq 0 ]; then echo "ALL PASSED"; else echo "FAILED: $FAILS"; exit 1; fi
