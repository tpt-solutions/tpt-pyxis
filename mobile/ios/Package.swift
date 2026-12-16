// swift-tools-version:5.9
// Copyright (c) 2026 TPT Solutions
// SPDX-License-Identifier: MIT OR Apache-2.0
//
// Swift package for the iOS SDK. UNVERIFIED: written on a machine without Xcode. Apple frameworks
// only (Foundation, Security, CryptoKit). The C library comes from build/PyxisCore.xcframework,
// which scripts/build-ios-lib.sh makes on macOS, so run that before building this package.

import PackageDescription

let package = Package(
    name: "PyxisSDK",
    platforms: [.iOS(.v15)],
    products: [
        .library(name: "PyxisSDK", targets: ["PyxisSDK"]),
    ],
    targets: [
        .binaryTarget(name: "PyxisCore", path: "build/PyxisCore.xcframework"),
        .target(name: "PyxisSDK", dependencies: ["PyxisCore"], path: "Sources/PyxisSDK"),
        .testTarget(name: "PyxisSDKTests", dependencies: ["PyxisSDK"], path: "Tests/PyxisSDKTests"),
    ]
)
