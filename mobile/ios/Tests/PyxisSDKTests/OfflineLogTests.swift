// Copyright (c) 2026 TPT Solutions
// SPDX-License-Identifier: MIT OR Apache-2.0
// UNVERIFIED: not compiled yet. Mirrors mobile/android/test/tpt/pyxis/log/OfflineLogCheck.java.
import XCTest
@testable import PyxisSDK

final class OfflineLogTests: XCTestCase {

    private var dir: URL!

    override func setUpWithError() throws {
        dir = FileManager.default.temporaryDirectory
            .appendingPathComponent("pyxis-offline-log-\(UUID().uuidString)", isDirectory: true)
    }

    override func tearDownWithError() throws {
        try? FileManager.default.removeItem(at: dir)
    }

    /// Same payloads as the Android check, so the two logs can be compared.
    private func payload(_ i: Int) -> [UInt8] {
        [UInt8](repeating: UInt8(i & 0xFF), count: (i * 37) % 500)
    }

    func testCRCCheckValue() {
        XCTAssertEqual(OfflineLog.crc32(Array("123456789".utf8)), 0xCBF4_3926)
    }

    func testRoundTripAcrossSegments() throws {
        let log = try OfflineLog(directory: dir, segmentMaxBytes: 2000)
        for i in 0..<50 {
            try log.append(payload(i))
        }
        log.close()

        let reopened = try OfflineLog(directory: dir, segmentMaxBytes: 2000)
        XCTAssertEqual(reopened.nextOffset, 50)
        let back = try reopened.read(from: 0, max: 50)
        XCTAssertEqual(back.map { $0.payload }, (0..<50).map { payload($0) })
    }

    func testTornTailIsCutOff() throws {
        let log = try OfflineLog(directory: dir, segmentMaxBytes: 2000)
        for i in 0..<5 { try log.append(payload(i)) }
        log.close()

        let names = try FileManager.default.contentsOfDirectory(atPath: dir.path)
            .filter { $0.hasSuffix(".seg") }.sorted()
        let handle = try FileHandle(forWritingTo: dir.appendingPathComponent(names.last!))
        try handle.seekToEnd()
        try handle.write(contentsOf: Data([0x05, 0x00, 0x00]))
        try handle.close()

        let recovered = try OfflineLog(directory: dir, segmentMaxBytes: 2000)
        XCTAssertEqual(recovered.nextOffset, 5)
    }

    func testDamageInEarlierSegmentIsRefused() throws {
        let log = try OfflineLog(directory: dir, segmentMaxBytes: 300)
        for i in 0..<10 { try log.append(payload(i)) }
        log.close()

        let names = try FileManager.default.contentsOfDirectory(atPath: dir.path)
            .filter { $0.hasSuffix(".seg") }.sorted()
        XCTAssertGreaterThan(names.count, 1)
        let first = dir.appendingPathComponent(names[0])
        var bytes = [UInt8](try Data(contentsOf: first))
        bytes[bytes.count - 1] ^= 0xFF   // corrupt the last byte of an earlier segment
        try Data(bytes).write(to: first)

        XCTAssertThrowsError(try OfflineLog(directory: dir, segmentMaxBytes: 300))
    }
}
