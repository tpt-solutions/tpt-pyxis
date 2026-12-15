// Copyright (c) 2026 TPT Solutions
// SPDX-License-Identifier: MIT OR Apache-2.0
package tpt.pyxis.sign;

import java.security.SecureRandom;
import java.util.Arrays;

import tpt.pyxis.Pyxis;

/**
 * Test-only Ed25519 signer with a random seed held in memory. The device uses
 * {@link KeystoreSigner}; this stands in where the Keystore is not wanted, such as the host JVM.
 * Signing goes through the same pyxis-core code as the device.
 */
public final class SoftwareSigner implements DeviceSigner {

    private final byte[] seed = new byte[32];
    private final byte[] publicKey;

    public SoftwareSigner() {
        new SecureRandom().nextBytes(seed);
        this.publicKey = Pyxis.ed25519PublicKey(seed);
    }

    @Override
    public byte[] publicKey() {
        return publicKey.clone();
    }

    @Override
    public byte[] sign(byte[] message) {
        return Pyxis.ed25519Sign(seed, message);
    }

    /** Wipes the seed. The signer must not be used afterwards. */
    public void destroy() {
        Arrays.fill(seed, (byte) 0);
    }
}
