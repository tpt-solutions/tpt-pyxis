#!/usr/bin/env bash
# Copyright (c) 2026 TPT Solutions
# SPDX-License-Identifier: MIT OR Apache-2.0
#
# Builds libpyxis_jni.so for one ABI: the Rust shim (rust/) and the hand-written JNI bridge
# (native/pyxis_jni.c), linked with the NDK clang. Called by Gradle (sdk/build.gradle) and by
# scripts/build-device-check.sh. Development tooling only (todo O3).
#
# Needs: ANDROID_NDK_HOME (NDK 27.x), cargo with the target for the ABI.
# Usage: scripts/build-jni.sh [abi] [outdir]
#   abi:    x86_64 (default), arm64-v8a, armeabi-v7a, x86
#   outdir: relative to mobile/android (default build/native); the .so goes to
#           <outdir>/lib/<abi>/libpyxis_jni.so
set -euo pipefail

ABI="${1:-x86_64}"
OUTDIR="${2:-build/native}"
HERE="$(cd "$(dirname "$0")/.." && pwd)"          # mobile/android
NDK="${ANDROID_NDK_HOME:?set ANDROID_NDK_HOME to the NDK root}"
NDK_BIN="$NDK/toolchains/llvm/prebuilt/windows-x86_64/bin"

case "$ABI" in
  x86_64)      RUST_TRIPLE=x86_64-linux-android;   CLANG_TRIPLE=x86_64-linux-android24 ;;
  arm64-v8a)   RUST_TRIPLE=aarch64-linux-android;  CLANG_TRIPLE=aarch64-linux-android24 ;;
  armeabi-v7a) RUST_TRIPLE=armv7-linux-androideabi; CLANG_TRIPLE=armv7a-linux-androideabi24 ;;
  x86)         RUST_TRIPLE=i686-linux-android;     CLANG_TRIPLE=i686-linux-android24 ;;
  *) echo "unsupported abi: $ABI" >&2; exit 2 ;;
esac

OUT="$HERE/$OUTDIR/lib/$ABI"
mkdir -p "$OUT"

echo "== Rust shim ($RUST_TRIPLE)"
(cd "$HERE/rust" && cargo build --release --target "$RUST_TRIPLE")

echo "== JNI bridge ($ABI)"
"$NDK_BIN/clang.exe" --target="$CLANG_TRIPLE" -fPIC -shared -Wall -Wextra -Werror \
  -Wl,-z,max-page-size=16384 -Wl,--gc-sections \
  -I "$HERE/../include" \
  -o "$OUT/libpyxis_jni.so" \
  "$HERE/native/pyxis_jni.c" \
  "$HERE/rust/target/$RUST_TRIPLE/release/libpyxis_android.a" \
  -lm -ldl -lc
echo "built $OUT/libpyxis_jni.so"
