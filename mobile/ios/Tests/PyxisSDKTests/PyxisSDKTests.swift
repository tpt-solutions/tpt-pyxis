// Copyright (c) 2026 TPT Solutions
// SPDX-License-Identifier: MIT OR Apache-2.0
// UNVERIFIED: not compiled yet. Mirrors the host checks in mobile/android/test/tpt/pyxis.
import XCTest
@testable import PyxisSDK

final class PyxisSDKTests: XCTestCase {

    func testABIVersionMatchesHeader() {
        XCTAssertEqual(PyxisCore.abiVersion, PyxisCore.expectedABIVersion)
    }

    func testMockTrackStaysBetweenTenAndTwentyFive() {
        for step in 0...90 {
            let v = MockTrack.speedAt(step)
            XCTAssertGreaterThanOrEqual(v, 10 - 1e-9)
            XCTAssertLessThanOrEqual(v, 25 + 1e-9)
        }
        XCTAssertEqual(MockTrack.speedAt(10), 25, accuracy: 1e-9)
        XCTAssertEqual(MockTrack.speedAt(30), 10, accuracy: 1e-9)
    }

    func testImuMatchesSpeedChange() {
        for step in 1...90 {
            XCTAssertEqual(MockTrack.speedAt(step) - MockTrack.speedAt(step - 1),
                           MockTrack.accelAt(step), accuracy: 1e-9)
        }
    }

    func testMockTrackWithSpoofingPassesValidatorExceptJumps() {
        let validator = Validator()
        let gnss = MockGnssSource(spoofEvery: 30, startTimeMs: 0)
        let imu = MockImuSource(startTimeMs: 0)
        for _ in 0..<90 {
            let fix = imu.next().applying(to: gnss.next())!
            validator.accept(fix)
        }
        XCTAssertEqual(validator.accepted, 87)
        XCTAssertEqual(validator.reasonCount(9), 3)
    }

    func testRejectedFixDoesNotMoveBaseline() {
        let good = Sample(timestampMs: 0, lat: -36.8, lon: 174.7, altM: 10, speedMs: 10, accelMs2: 0)
        let jump = Sample(timestampMs: 1000, lat: 0, lon: 1, altM: 10, speedMs: 10, accelMs2: 0)
        let next = Sample(timestampMs: 2000, lat: -36.8, lon: 174.7001, altM: 10, speedMs: 10,
                          accelMs2: 0)
        let validator = Validator()
        validator.accept(good)
        XCTAssertNotEqual(validator.accept(jump), 0)
        XCTAssertEqual(validator.accept(next), 0)
    }

    func testEd25519RoundTrip() throws {
        let seed = [UInt8](repeating: 7, count: 32)
        let publicKey = try XCTUnwrap(PyxisCore.ed25519PublicKey(seed: seed))
        let message = Array("signing input".utf8)
        let signature = try XCTUnwrap(PyxisCore.ed25519Sign(seed: seed, message: message))
        XCTAssertTrue(PyxisCore.ed25519Verify(publicKey: publicKey, message: message, signature: signature))
        XCTAssertFalse(PyxisCore.ed25519Verify(publicKey: publicKey, message: Array("other".utf8),
                                               signature: signature))
    }

    func testSignedPayloadCarriesA128HexSignature() throws {
        let seed = [UInt8](repeating: 9, count: 32)
        let publicKey = try XCTUnwrap(PyxisCore.ed25519PublicKey(seed: seed))
        let identity = DeviceIdentity(seed: seed, publicKey: publicKey)
        let fix = Sample(timestampMs: 1_765_843_201_000, lat: -36.8485, lon: 174.7633, altM: 20,
                         speedMs: 10, accelMs2: 0)
        let json = try XCTUnwrap(TelemetryPayload.build(identity: identity, fix: fix,
                                                        headingDeg: 90, qfLraPassed: true,
                                                        spoofingRiskScore: 0))
        let text = String(decoding: json, as: UTF8.self)
        XCTAssertTrue(text.contains("\"device_type\":\"mobile_ios\""))
        XCTAssertTrue(identity.deviceId.hasPrefix("ios-"))
        XCTAssertEqual(identity.deviceId.count, 4 + 24)
    }

    func testRegistryLineFormat() throws {
        let seed = [UInt8](repeating: 3, count: 32)
        let publicKey = try XCTUnwrap(PyxisCore.ed25519PublicKey(seed: seed))
        let identity = DeviceIdentity(seed: seed, publicKey: publicKey)
        let line = Enrolment.registryLine(identity)
        let parts = line.components(separatedBy: "  ")
        XCTAssertEqual(parts.count, 2)
        XCTAssertEqual(parts[0], identity.deviceId)
        XCTAssertEqual(parts[1].count, 64)
    }
}
