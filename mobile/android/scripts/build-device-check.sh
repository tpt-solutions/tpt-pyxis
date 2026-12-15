#!/usr/bin/env bash
# Copyright (c) 2026 TPT Solutions
# SPDX-License-Identifier: MIT OR Apache-2.0
#
# Builds the on-device bridge check (test/device) as a debug-signed APK, without Gradle.
# Development tooling only: nothing built here ships in the SDK (todo O3).
#
# Needs: ANDROID_HOME (SDK with platforms/android-35 and build-tools/35.0.0),
#        ANDROID_NDK_HOME (NDK 27.x), cargo with the x86_64-linux-android target, JDK on PATH.
# Usage: scripts/build-device-check.sh [abi]   (abi: x86_64 (default), arm64-v8a)
set -euo pipefail

ABI="${1:-x86_64}"
HERE="$(cd "$(dirname "$0")/.." && pwd)"          # mobile/android
SDK="${ANDROID_HOME:?set ANDROID_HOME to the SDK root}"
NDK="${ANDROID_NDK_HOME:?set ANDROID_NDK_HOME to the NDK root}"
BT="$SDK/build-tools/35.0.0"
PLATFORM_JAR="$SDK/platforms/android-35/android.jar"
NDK_BIN="$NDK/toolchains/llvm/prebuilt/windows-x86_64/bin"
OUT="$HERE/build/device/$ABI"

case "$ABI" in
  x86_64)      RUST_TRIPLE=x86_64-linux-android;  CLANG_TRIPLE=x86_64-linux-android24 ;;
  arm64-v8a)   RUST_TRIPLE=aarch64-linux-android; CLANG_TRIPLE=aarch64-linux-android24 ;;
  *) echo "unsupported abi: $ABI" >&2; exit 2 ;;
esac

rm -rf "$OUT"
mkdir -p "$OUT/classes" "$OUT/dex" "$OUT/apk/lib/$ABI"

echo "== 1. Rust static library ($RUST_TRIPLE)"
(cd "$HERE/rust" && cargo build --release --target "$RUST_TRIPLE")

echo "== 2. JNI bridge (.so)"
"$NDK_BIN/clang.exe" --target="$CLANG_TRIPLE" -fPIC -shared -Wall -Wextra -Werror \
  -Wl,-z,max-page-size=16384 -Wl,--gc-sections \
  -I "$HERE/../include" \
  -o "$OUT/apk/lib/$ABI/libpyxis_jni.so" \
  "$HERE/native/pyxis_jni.c" \
  "$HERE/rust/target/$RUST_TRIPLE/release/libpyxis_android.a" \
  -lm -ldl -lc

echo "== 3. Java (wrapper, host check, activity)"
find "$HERE/java" "$HERE/test/tpt" "$HERE/test/device" -name "*.java" | while read -r f; do printf "\"%s\"\n" "$(cygpath -m "$f")"; done > "$OUT/sources.txt"
javac -Xlint:all -Xlint:-options -cp "$PLATFORM_JAR" -d "$OUT/classes" @"$OUT/sources.txt"

echo "== 4. dex"
find "$OUT/classes" -name "*.class" | while read -r f; do cygpath -m "$f"; done > "$OUT/classes.txt"
java -cp "$BT/lib/d8.jar" com.android.tools.r8.D8 --release --min-api 24 \
  --lib "$PLATFORM_JAR" --output "$OUT/dex" @"$OUT/classes.txt"

echo "== 5. manifest and resources (aapt2)"
"$BT/aapt2.exe" link -o "$OUT/app-unsigned.apk" \
  --manifest "$HERE/test/device/AndroidManifest.xml" \
  -I "$PLATFORM_JAR" --min-sdk-version 24 --target-sdk-version 35

echo "== 6. add dex and native library"
cp "$OUT/dex/classes.dex" "$OUT/apk/classes.dex"
(cd "$OUT/apk" && jar uf "$OUT/app-unsigned.apk" classes.dex "lib/$ABI/libpyxis_jni.so")

echo "== 7. align and sign (debug key)"
KS="$HERE/build/device/debug.keystore"
if [ ! -f "$KS" ]; then
  keytool -genkeypair -keystore "$KS" -storepass android -keypass android \
    -alias androiddebugkey -dname "CN=Android Debug,O=Android,C=US" \
    -keyalg RSA -keysize 2048 -validity 10000 >/dev/null
fi
"$BT/zipalign.exe" -f -p 4 "$OUT/app-unsigned.apk" "$OUT/app-aligned.apk"
java -jar "$BT/lib/apksigner.jar" sign --ks "$KS" --ks-pass pass:android \
  --key-pass pass:android --out "$OUT/pyxis-check.apk" "$OUT/app-aligned.apk"

echo "APK: $OUT/pyxis-check.apk"
