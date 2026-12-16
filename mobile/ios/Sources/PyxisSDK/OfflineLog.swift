// Copyright (c) 2026 TPT Solutions
// SPDX-License-Identifier: MIT OR Apache-2.0
// UNVERIFIED on Apple platforms. Port of mobile/android/java/tpt/pyxis/log/OfflineLog.java, using
// Foundation only so it also compiles on other platforms for cross-checks.
import Foundation

/// Append-only offline buffer in the broker's on-disk format (pyxis-broker, log.rs), so Android,
/// iOS and the broker can read each other's files.
///
/// Layout: `<dir>/<base offset, 20 digits>.seg`. Each record is `[len: u32 LE][crc32: u32 LE]`
/// followed by the payload. The CRC-32 covers the length bytes and the payload.
///
/// Recovery: on open, the last segment is scanned and a torn or corrupt tail is cut off. Damage in
/// an earlier segment is an error. Every append is synced before it returns. Not thread-safe.
public final class OfflineLog {

    public static let headerLen = 8
    /// Largest payload accepted, in bytes. Matches the broker and the Android SDK.
    public static let maxRecordLen = 16 * 1024 * 1024
    /// Default roll size. Smaller than the broker's 64 MiB, which suits a phone.
    public static let defaultSegmentMaxBytes = 4 * 1024 * 1024
    static let suffix = ".seg"

    public struct Entry: Equatable {
        public let offset: Int
        public let payload: [UInt8]
    }

    public enum LogError: Error, Equatable {
        case payloadTooLarge(Int)
        case gap(base: Int, expected: Int)
        case damagedNotLast(base: Int)
        case segmentExists(String)
        case readFailed(base: Int)
        case io(String)
    }

    private final class Segment {
        let base: Int
        var count = 0
        var bytes = 0

        init(base: Int) {
            self.base = base
        }
    }

    private let dir: URL
    private let segmentMaxBytes: Int
    private var segments: [Segment] = []
    private var active: FileHandle?
    /// Offset the next append will get. Equal to the number of records stored.
    public private(set) var nextOffset = 0

    /// Opens or creates the log in `directory`, recovering from a torn tail if needed.
    public init(directory: URL, segmentMaxBytes: Int = OfflineLog.defaultSegmentMaxBytes) throws {
        precondition(segmentMaxBytes >= OfflineLog.headerLen + 1, "segmentMaxBytes too small")
        self.dir = directory
        self.segmentMaxBytes = segmentMaxBytes
        do {
            try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        } catch {
            throw LogError.io("cannot create \(directory.path): \(error)")
        }

        let names = (try? FileManager.default.contentsOfDirectory(atPath: directory.path)) ?? []
        let bases = names.compactMap(OfflineLog.parseSegmentName).sorted()

        var expected = 0
        for (i, base) in bases.enumerated() {
            guard base == expected else {
                throw LogError.gap(base: base, expected: expected)
            }
            let segment = Segment(base: base)
            try scan(segment, isLast: i == bases.count - 1)
            segments.append(segment)
            expected = base + segment.count
        }
        nextOffset = expected

        if segments.isEmpty {
            segments.append(Segment(base: 0))
        }
        let tail = segments[segments.count - 1]
        let url = segmentURL(tail.base)
        if !FileManager.default.fileExists(atPath: url.path) {
            _ = FileManager.default.createFile(atPath: url.path, contents: nil)
        }
        guard let handle = FileHandle(forUpdatingAtPath: url.path) else {
            throw LogError.io("cannot open \(url.path)")
        }
        try seek(handle, to: tail.bytes)
        active = handle
    }

    deinit {
        try? active?.close()
    }

    /// Appends one payload and syncs it. Returns the record's offset.
    @discardableResult
    public func append(_ payload: [UInt8]) throws -> Int {
        guard payload.count <= OfflineLog.maxRecordLen else {
            throw LogError.payloadTooLarge(payload.count)
        }
        let recordBytes = OfflineLog.headerLen + payload.count
        if let tail = segments.last, tail.count > 0, tail.bytes + recordBytes > segmentMaxBytes {
            try roll()
        }
        let tail = segments[segments.count - 1]

        let lenBytes = OfflineLog.le32(UInt32(payload.count))
        let crc = OfflineLog.crc32(payload, seed: OfflineLog.crc32(lenBytes))
        var record = lenBytes
        record.append(contentsOf: OfflineLog.le32(crc))
        record.append(contentsOf: payload)

        guard let handle = active else {
            throw LogError.io("log is closed")
        }
        do {
            try handle.write(contentsOf: Data(record))
            try handle.synchronize()
        } catch {
            throw LogError.io("append failed: \(error)")
        }
        tail.count += 1
        tail.bytes += recordBytes
        let offset = nextOffset
        nextOffset += 1
        return offset
    }

    /// Reads up to `max` records starting at `from`. Returns fewer if the log ends first.
    public func read(from: Int, max: Int) throws -> [Entry] {
        var out: [Entry] = []
        guard max > 0 else { return out }
        for segment in segments where segment.base + segment.count > from {
            let data = try Data(contentsOf: segmentURL(segment.base))
            let bytes = [UInt8](data)
            var pos = 0
            var index = segment.base
            while index < segment.base + segment.count && out.count < max {
                guard let parsed = OfflineLog.parseRecord(bytes, at: pos) else {
                    throw LogError.readFailed(base: segment.base)
                }
                let (payload, next) = parsed
                if index >= from {
                    out.append(Entry(offset: index, payload: payload))
                }
                pos = next
                index += 1
            }
            if out.count >= max { break }
        }
        return out
    }

    public func close() {
        try? active?.close()
        active = nil
    }

    // MARK: - Segments

    private func roll() throws {
        try active?.synchronize()
        try active?.close()
        active = nil
        let base = nextOffset
        let url = segmentURL(base)
        if FileManager.default.fileExists(atPath: url.path) {
            throw LogError.segmentExists(url.lastPathComponent)
        }
        _ = FileManager.default.createFile(atPath: url.path, contents: nil)
        segments.append(Segment(base: base))
        guard let handle = FileHandle(forUpdatingAtPath: url.path) else {
            throw LogError.io("cannot open \(url.path)")
        }
        active = handle
    }

    /// Counts the valid records in a segment. For the last segment, a torn or corrupt tail is
    /// truncated; for any other segment it is an error.
    private func scan(_ segment: Segment, isLast: Bool) throws {
        let url = segmentURL(segment.base)
        let bytes = [UInt8]((try? Data(contentsOf: url)) ?? Data())
        var pos = 0
        var count = 0
        var damaged = false
        while pos < bytes.count {
            guard let parsed = OfflineLog.parseRecord(bytes, at: pos) else {
                damaged = true
                break
            }
            let next = parsed.1
            count += 1
            pos = next
        }

        if damaged {
            guard isLast else {
                throw LogError.damagedNotLast(base: segment.base)
            }
            guard let handle = FileHandle(forUpdatingAtPath: url.path) else {
                throw LogError.io("cannot open \(url.path)")
            }
            try handle.truncateFile(atOffset: UInt64(pos))
            try handle.close()
        }
        segment.count = count
        segment.bytes = pos
    }

    private func segmentURL(_ base: Int) -> URL {
        dir.appendingPathComponent(OfflineLog.segmentName(base))
    }

    static func segmentName(_ base: Int) -> String {
        let digits = String(base)
        return String(repeating: "0", count: max(0, 20 - digits.count)) + digits + suffix
    }

    /// "00000000000000000042.seg" -> 42. Nil for any other name.
    static func parseSegmentName(_ name: String) -> Int? {
        guard name.hasSuffix(suffix) else { return nil }
        let digits = String(name.dropLast(suffix.count))
        guard digits.count == 20, digits.allSatisfy({ $0 >= "0" && $0 <= "9" }) else { return nil }
        return Int(digits)
    }

    private func seek(_ handle: FileHandle, to offset: Int) throws {
        do {
            try handle.seek(toOffset: UInt64(offset))
        } catch {
            throw LogError.io("seek failed: \(error)")
        }
    }

    // MARK: - Records

    /// Parses one record at `pos`. Returns the payload and the position after it, or nil if the
    /// record is short, oversized, or fails its CRC.
    static func parseRecord(_ bytes: [UInt8], at pos: Int) -> ([UInt8], Int)? {
        guard pos + headerLen <= bytes.count else { return nil }
        let lenBytes = Array(bytes[pos..<pos + 4])
        let len = Int(le32Value(bytes, at: pos))
        let storedCrc = le32Value(bytes, at: pos + 4)
        guard len <= maxRecordLen, pos + headerLen + len <= bytes.count else { return nil }
        let payload = Array(bytes[(pos + headerLen)..<(pos + headerLen + len)])
        let crc = crc32(payload, seed: crc32(lenBytes))
        guard crc == storedCrc else { return nil }
        return (payload, pos + headerLen + len)
    }

    static func le32(_ v: UInt32) -> [UInt8] {
        [UInt8(v & 0xFF), UInt8((v >> 8) & 0xFF), UInt8((v >> 16) & 0xFF), UInt8((v >> 24) & 0xFF)]
    }

    static func le32Value(_ bytes: [UInt8], at pos: Int) -> UInt32 {
        UInt32(bytes[pos]) | UInt32(bytes[pos + 1]) << 8 | UInt32(bytes[pos + 2]) << 16
            | UInt32(bytes[pos + 3]) << 24
    }

    // MARK: - CRC-32 (IEEE 802.3, reflected, as used by zlib and java.util.zip.CRC32)

    static let crcTable: [UInt32] = (0..<256).map { i -> UInt32 in
        var c = UInt32(i)
        for _ in 0..<8 {
            c = (c & 1) != 0 ? (0xEDB8_8320 ^ (c >> 1)) : (c >> 1)
        }
        return c
    }

    /// CRC-32 of `bytes`, continuing from `seed` (a previous result), so parts can be chained.
    public static func crc32(_ bytes: [UInt8], seed: UInt32 = 0) -> UInt32 {
        var c = seed ^ 0xFFFF_FFFF
        for b in bytes {
            c = crcTable[Int((c ^ UInt32(b)) & 0xFF)] ^ (c >> 8)
        }
        return c ^ 0xFFFF_FFFF
    }
}
