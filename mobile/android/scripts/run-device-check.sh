#!/usr/bin/env bash
# Copyright (c) 2026 TPT Solutions
# SPDX-License-Identifier: MIT OR Apache-2.0
#
# Installs the device-check APK (built by build-device-check.sh) on the running emulator or
# device, and checks two things:
#   1. the bridge checks pass (CheckActivity, logcat tag PyxisCheck);
#   2. the foreground service runs, logs samples, rejects the injected jump, and shows its
#      notification (DemoActivity -> PyxisService, logcat tag PyxisService).
# Exits non-zero on any failure.
#
# Usage: scripts/run-device-check.sh [abi] [seconds]   (defaults: x86_64, 15)
set -uo pipefail

ABI="${1:-x86_64}"
SECONDS_TO_RUN="${2:-15}"
HERE="$(cd "$(dirname "$0")/.." && pwd)"
SDK="${ANDROID_HOME:?set ANDROID_HOME to the SDK root}"
ADB="$SDK/platform-tools/adb.exe"
APK="${PYXIS_APK:-$HERE/build/device/$ABI/pyxis-check.apk}"
PKG=tpt.pyxis.check
FAILS=0

pass() { echo "PASS  $1"; }
fail() { echo "FAIL  $1"; FAILS=$((FAILS + 1)); }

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

# Runtime permissions, so the demo does not stop at a dialog.
"$ADB" shell pm grant "$PKG" android.permission.ACCESS_FINE_LOCATION
"$ADB" shell pm grant "$PKG" android.permission.POST_NOTIFICATIONS >/dev/null 2>&1 || true   # not a permission before API 33

echo "== bridge checks"
"$ADB" logcat -c
"$ADB" shell am start -W -n "$PKG/tpt.pyxis.check.CheckActivity" >/dev/null
sleep 3
RESULT="$("$ADB" logcat -d -s PyxisCheck:I | tr -d '\r')"
echo "$RESULT" | grep -q "RESULT: ALL PASSED" && pass "bridge, mock and offline log checks (CheckActivity)" || fail "bridge checks"

echo "== foreground service"
"$ADB" logcat -c
# A battery-exemption dialog left over from an earlier run sits on top and swallows the new
# launch (am start is delivered to the existing instance). Clear it first.
"$ADB" shell am force-stop com.android.settings
"$ADB" shell am force-stop "$PKG"
"$ADB" shell input keyevent KEYCODE_HOME
sleep 2
"$ADB" shell am start -W -n "$PKG/tpt.pyxis.demo.DemoActivity" >/dev/null
# Wait for at least the requested time and two summaries (ten samples, so the injected jump has
# happened). A cold emulator can be slow to start the worker, so allow up to 90 s more.
START_TS=$(date +%s)
while :; do
    N=$("$ADB" logcat -d -s PyxisService:V | tr -d "\r" | grep -c "sample [0-9]*: accepted")
    ELAPSED=$(( $(date +%s) - START_TS ))
    { [ "$N" -ge 2 ] && [ "$ELAPSED" -ge "$SECONDS_TO_RUN" ]; } && break
    [ "$ELAPSED" -ge $(( SECONDS_TO_RUN + 90 )) ] && break
    sleep 2
done

SVC="$("$ADB" shell dumpsys activity services "$PKG" | tr -d '\r')"
echo "$SVC" | grep -q "isForeground=true" && pass "service is in the foreground" || fail "service is in the foreground"

LOG="$("$ADB" logcat -d -s PyxisService:V PyxisDemo:W | tr -d '\r')"
SAMPLES=$(echo "$LOG" | grep -c "sample [0-9]*: accepted")
[ "$SAMPLES" -ge 2 ] && pass "service logged $SAMPLES summaries" || fail "service logged summaries (got $SAMPLES)"
echo "$LOG" | grep -q "rejected, reason 9" && pass "injected jump rejected as ImpliedSpeed (9)" || fail "injected jump rejected"
BUFFERED="$(echo "$LOG" | grep -o "buffered [0-9]*" | tail -1 | awk '{print $2}')"
[ "${BUFFERED:-0}" -ge 2 ] && pass "accepted fixes written to the offline log (buffered $BUFFERED)" || fail "accepted fixes buffered (got ${BUFFERED:-none})"

NOTE="$("$ADB" shell dumpsys notification --noredact 2>/dev/null | tr -d '\r' | grep -c "Pyxis telemetry")"
[ "$NOTE" -ge 1 ] && pass "notification is posted" || fail "notification is posted"

CRASHES="$("$ADB" logcat -d | tr -d '\r' | grep -c "FATAL EXCEPTION")"
[ "$CRASHES" -eq 0 ] && pass "no fatal exceptions" || fail "no fatal exceptions (got $CRASHES)"

"$ADB" shell am force-stop "$PKG"
echo
if [ "$FAILS" -eq 0 ]; then echo "ALL PASSED"; else echo "FAILED: $FAILS"; exit 1; fi
