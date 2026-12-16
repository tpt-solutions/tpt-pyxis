// Copyright (c) 2026 TPT Solutions
// SPDX-License-Identifier: MIT OR Apache-2.0
// UNVERIFIED: not compiled yet.
import Foundation

#if canImport(Security)
import Security
#endif

/// Keeps the device's 32-byte Ed25519 seed in the Keychain.
///
/// Unlike Android, there is no wrapping key: iOS Secure Enclave keys are P-256 only, so Ed25519
/// cannot live there. The seed is a Keychain generic-password item, readable only while the device
/// is unlocked and never restored to another device (`ThisDeviceOnly`). Signing reads the seed
/// through pyxis-core, the same code the Android SDK uses.
public enum DeviceKeyStore {
    static let service = "tpt.pyxis.device-key"
    static let account = "ed25519-seed-v1"
    static let seedBytes = 32

    public enum Failure: Error, Equatable {
        case randomFailed
        case keychain(Int32)
        case badSeed
        case unsupportedPlatform
    }

#if canImport(Security)
    /// The seed, creating and storing one on first use.
    public static func loadOrCreate() throws -> [UInt8] {
        if let seed = try load() {
            return seed
        }
        var seed = [UInt8](repeating: 0, count: seedBytes)
        guard SecRandomCopyBytes(kSecRandomDefault, seedBytes, &seed) == errSecSuccess else {
            throw Failure.randomFailed
        }
        try store(seed)
        return seed
    }

    static func load() throws -> [UInt8]? {
        let query: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecAttrAccount as String: account,
            kSecReturnData as String: true,
            kSecMatchLimit as String: kSecMatchLimitOne,
        ]
        var item: CFTypeRef?
        let status = SecItemCopyMatching(query as CFDictionary, &item)
        if status == errSecItemNotFound {
            return nil
        }
        guard status == errSecSuccess else {
            throw Failure.keychain(Int32(status))
        }
        guard let data = item as? Data, data.count == seedBytes else {
            throw Failure.badSeed
        }
        return [UInt8](data)
    }

    static func store(_ seed: [UInt8]) throws {
        let attributes: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecAttrAccount as String: account,
            kSecValueData as String: Data(seed),
            kSecAttrAccessible as String: kSecAttrAccessibleWhenUnlockedThisDeviceOnly,
        ]
        let status = SecItemAdd(attributes as CFDictionary, nil)
        guard status == errSecSuccess else {
            throw Failure.keychain(Int32(status))
        }
    }
#else
    /// Only Apple platforms have a Keychain. Other platforms build this file for cross-checks.
    public static func loadOrCreate() throws -> [UInt8] {
        throw Failure.unsupportedPlatform
    }
#endif
}
