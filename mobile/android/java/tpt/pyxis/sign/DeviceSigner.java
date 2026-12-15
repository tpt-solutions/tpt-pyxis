// Copyright (c) 2026 TPT Solutions
// SPDX-License-Identifier: MIT OR Apache-2.0
package tpt.pyxis.sign;

/**
 * Ed25519 signing for telemetry payloads. The private key stays with the implementation: on the
 * device it lives in the Android Keystore and is never exported.
 */
public interface DeviceSigner {

    /** The raw 32-byte Ed25519 public key. */
    byte[] publicKey();

    /** Signs {@code message} and returns the raw 64-byte Ed25519 signature. */
    byte[] sign(byte[] message) throws Exception;
}
