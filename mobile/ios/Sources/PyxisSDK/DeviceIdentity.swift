// Copyright (c) 2026 TPT Solutions
// SPDX-License-Identifier: MIT OR Apache-2.0
// UNVERIFIED: not compiled yet.
import Foundation

#if canImport(CryptoKit)
import CryptoKit
#endif

/// The device's signing identity: the Keychain seed, its public key, and a stable device id.
public struct DeviceIdentity {
    public let seed: [UInt8]
    public let publicKey: [UInt8]

    /// "ios-" and 24 lowercase hex characters of SHA-256(public key). Changes only with the key.
    public var deviceId: String {
#if canImport(CryptoKit)
        let digest = SHA256.hash(data: publicKey)
        return "ios-" + digest.prefix(12).map { String(format: "%02x", $0) }.joined()
#else
        // Only Apple platforms derive the id. Other platforms build the SDK for cross-checks only.
        fatalError("deviceId needs CryptoKit")
#endif
    }

    public static func loadOrCreate() throws -> DeviceIdentity {
        let seed = try DeviceKeyStore.loadOrCreate()
        guard let publicKey = PyxisCore.ed25519PublicKey(seed: seed) else {
            throw DeviceKeyStore.Failure.badSeed
        }
        return DeviceIdentity(seed: seed, publicKey: publicKey)
    }

    /// Signs with the device key, in pyxis-core. Nil only if the core rejects the input.
    public func sign(_ message: [UInt8]) -> [UInt8]? {
        PyxisCore.ed25519Sign(seed: seed, message: message)
    }
}

/// Builds signed UTP documents from accepted fixes.
public enum TelemetryPayload {
    /// HDOP used until the source reports one. Same placeholder as the Android SDK.
    public static let hdopPlaceholder = 1.0
    /// UTP device_type for iOS.
    public static let deviceTypeIOS: Int32 = 0

    /// The signed UTP JSON for one accepted fix.
    public static func build(identity: DeviceIdentity, fix: Sample, headingDeg: Double,
                             qfLraPassed: Bool, spoofingRiskScore: Double) -> [UInt8]? {
        let doc = UtpDocument(
            deviceId: identity.deviceId,
            deviceType: deviceTypeIOS,
            timestampUtc: fix.timestampMs,
            lat: fix.lat,
            lon: fix.lon,
            altM: fix.altM,
            hdop: hdopPlaceholder,
            speedMs: fix.speedMs,
            headingDeg: headingDeg,
            accelMs2: fix.accelMs2,
            qfLraPassed: qfLraPassed,
            spoofingRiskScore: spoofingRiskScore)
        guard let input = PyxisCore.signingInput(doc),
              let signature = identity.sign(input) else {
            return nil
        }
        return PyxisCore.encodeSigned(doc, signature: signature)
    }
}

/// Enrolment stub, as on Android: writes the registry line for an operator to copy into the
/// ingest registry. Nothing is sent to a server.
public enum Enrolment {
    public static let requestFileName = "enrolment-request.txt"

    /// "<device_id>  <64 lowercase hex chars of the public key>", the ingest registry's line format.
    public static func registryLine(_ identity: DeviceIdentity) -> String {
        identity.deviceId + "  " + identity.publicKey.map { String(format: "%02x", $0) }.joined()
    }

    /// Writes the request file into `directory` atomically and returns its URL.
    public static func writeRequest(_ identity: DeviceIdentity, to directory: URL) throws -> URL {
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        let body = "# Pyxis enrolment request. Copy the line below into the ingest registry.\n"
            + "# Phase 0: manual. Nothing is trusted until the line is in the registry.\n"
            + registryLine(identity) + "\n"
        let url = directory.appendingPathComponent(requestFileName)
        try Data(body.utf8).write(to: url, options: .atomic)
        return url
    }
}
