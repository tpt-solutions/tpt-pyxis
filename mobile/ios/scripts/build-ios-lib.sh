#!/usr/bin/env bash
# Copyright (c) 2026 TPT Solutions
# SPDX-License-Identifier: MIT OR Apache-2.0
#
# Builds build/PyxisCore.xcframework for the Swift package: the Rust shim (rust/) for an iOS
# device and for the arm64 simulator, with pyxis.h and its module map as headers.
#
# UNVERIFIED: written on a Windows machine. It needs macOS, Xcode (xcodebuild), and the Rust targets
# aarch64-apple-ios and aarch64-apple-ios-sim (rustup target add ...). Run it on a Mac first.
# Development tooling only: nothing built here ships in the SDK (todo O3).
set -euo pipefail

if [ "$(uname -s)" != "Darwin" ]; then
  echo "build-ios-lib.sh needs macOS and Xcode" >&2
  exit 2
fi

HERE="$(cd "$(dirname "$0")/.." && pwd)"   # mobile/ios
INCLUDE="$HERE/../include"
HEADERS="$HERE/build/headers"

echo "== Rust shim: device and simulator"
(cd "$HERE/rust" && cargo build --release --target aarch64-apple-ios)
(cd "$HERE/rust" && cargo build --release --target aarch64-apple-ios-sim)

echo "== headers and module map"
rm -rf "$HEADERS"
mkdir -p "$HEADERS"
cp "$INCLUDE/pyxis.h" "$HEADERS/pyxis.h"
cp "$HERE/Sources/CPyxis/module.modulemap" "$HEADERS/module.modulemap"

echo "== xcframework"
rm -rf "$HERE/build/PyxisCore.xcframework"
xcodebuild -create-xcframework \
  -library "$HERE/rust/target/aarch64-apple-ios/release/libpyxis_ios.a" -headers "$HEADERS" \
  -library "$HERE/rust/target/aarch64-apple-ios-sim/release/libpyxis_ios.a" -headers "$HEADERS" \
  -output "$HERE/build/PyxisCore.xcframework"

echo "built $HERE/build/PyxisCore.xcframework"
