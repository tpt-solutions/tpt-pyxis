// Copyright (c) 2026 TPT Solutions
// SPDX-License-Identifier: MIT OR Apache-2.0
// UNVERIFIED: not compiled yet (no Xcode on the machine it was written on).
import CPyxis
import Foundation

/// One telemetry sample, as the core checks it.
public struct Sample: Equatable {
    /// UTC milliseconds.
    public var timestampMs: Int64
    public var lat: Double
    public var lon: Double
    public var altM: Double
    public var speedMs: Double
    public var accelMs2: Double

    public init(timestampMs: Int64, lat: Double, lon: Double, altM: Double, speedMs: Double,
                accelMs2: Double) {
        self.timestampMs = timestampMs
        self.lat = lat
        self.lon = lon
        self.altM = altM
        self.speedMs = speedMs
        self.accelMs2 = accelMs2
    }

    var cValue: PyxisSample {
        PyxisSample(timestamp_ms: timestampMs, lat: lat, lon: lon, alt_m: altM,
                    speed_ms: speedMs, accel_ms2: accelMs2)
    }
}

/// One UTP document without its signature.
public struct UtpDocument {
    public var deviceId: String
    /// 0 = mobile_ios, 1 = mobile_android, 2 = esp32_tracker.
    public var deviceType: Int32
    public var timestampUtc: Int64
    public var lat: Double
    public var lon: Double
    public var altM: Double
    public var hdop: Double
    public var speedMs: Double
    public var headingDeg: Double
    public var accelMs2: Double
    public var qfLraPassed: Bool
    public var spoofingRiskScore: Double

    /// Calls `body` with a C struct whose `device_id` pointer is valid only inside the call.
    func withCStruct<R>(_ body: (UnsafePointer<PyxisUtp>) -> R) -> R {
        deviceId.withCString { cId in
            var c = PyxisUtp(device_id: cId, device_type: deviceType, timestamp_utc: timestampUtc,
                             lat: lat, lon: lon, alt_m: altM, hdop: hdop, speed_ms: speedMs,
                             heading_deg: headingDeg, accel_ms2: accelMs2,
                             qf_lra_passed: qfLraPassed ? 1 : 0,
                             spoofing_risk_score: spoofingRiskScore)
            return withUnsafePointer(to: &c) { body($0) }
        }
    }
}

/// Thin wrappers over the C ABI in mobile/include/pyxis.h. All checks run in pyxis-core.
public enum PyxisCore {
    /// The ABI version this Swift code was written against.
    public static let expectedABIVersion: UInt32 = 3
    /// Output buffer for UTP documents. Matches the core's MAX_INPUT_LEN.
    static let utpBufferBytes = 4096

    public static var abiVersion: UInt32 { pyxis_abi_version() }

    /// Single-sample QF_LRA check. 0 is accepted; other values are reason codes.
    public static func checkSample(_ sample: Sample) -> Int32 {
        var c = sample.cValue
        return pyxis_check_sample(&c)
    }

    /// Transition check against the previous accepted sample (nil for the first one).
    public static func checkTransition(prev: Sample?, next: Sample) -> Int32 {
        var nextC = next.cValue
        guard let prev = prev else {
            return pyxis_check_transition(nil, &nextC)
        }
        var prevC = prev.cValue
        return pyxis_check_transition(&prevC, &nextC)
    }

    /// The canonical bytes to sign: the document without its signature member.
    public static func signingInput(_ doc: UtpDocument) -> [UInt8]? {
        doc.withCStruct { cDoc in
            var buffer = [UInt8](repeating: 0, count: utpBufferBytes)
            let n = pyxis_utp_signing_input(cDoc, &buffer, buffer.count)
            return n >= 0 ? Array(buffer.prefix(Int(n))) : nil
        }
    }

    /// The signed UTP JSON document. `signature` must be 64 bytes (an Ed25519 signature).
    public static func encodeSigned(_ doc: UtpDocument, signature: [UInt8]) -> [UInt8]? {
        guard signature.count == 64 else { return nil }
        let signatureHex = Array(signature.map { String(format: "%02x", $0) }.joined().utf8)
        guard signatureHex.count == Int(PYXIS_SIGNATURE_HEX_LEN) else { return nil }
        return doc.withCStruct { cDoc in
            var buffer = [UInt8](repeating: 0, count: utpBufferBytes)
            let n = pyxis_utp_encode_signed(cDoc, signatureHex, &buffer, buffer.count)
            return n >= 0 ? Array(buffer.prefix(Int(n))) : nil
        }
    }

    /// The 32-byte Ed25519 public key for a 32-byte seed (RFC 8032).
    public static func ed25519PublicKey(seed: [UInt8]) -> [UInt8]? {
        guard seed.count == 32 else { return nil }
        var out = [UInt8](repeating: 0, count: 32)
        let rc = seed.withUnsafeBufferPointer { s in
            out.withUnsafeMutableBufferPointer { o in
                pyxis_ed25519_public_key(s.baseAddress, o.baseAddress)
            }
        }
        return rc == 0 ? out : nil
    }

    /// A 64-byte Ed25519 signature over `message`, made with the seed.
    public static func ed25519Sign(seed: [UInt8], message: [UInt8]) -> [UInt8]? {
        guard seed.count == 32, !message.isEmpty else { return nil }
        var sig = [UInt8](repeating: 0, count: 64)
        let rc = seed.withUnsafeBufferPointer { s in
            message.withUnsafeBufferPointer { m in
                sig.withUnsafeMutableBufferPointer { o in
                    pyxis_ed25519_sign(s.baseAddress, m.baseAddress, m.count, o.baseAddress)
                }
            }
        }
        return rc == 0 ? sig : nil
    }

    /// Strict Ed25519 verification. False for any malformed input, not only a bad signature.
    public static func ed25519Verify(publicKey: [UInt8], message: [UInt8], signature: [UInt8]) -> Bool {
        guard publicKey.count == 32, signature.count == 64, !message.isEmpty else { return false }
        let rc = publicKey.withUnsafeBufferPointer { pk in
            message.withUnsafeBufferPointer { m in
                signature.withUnsafeBufferPointer { sig in
                    pyxis_ed25519_verify(pk.baseAddress, m.baseAddress, m.count, sig.baseAddress)
                }
            }
        }
        return rc == 1
    }
}
