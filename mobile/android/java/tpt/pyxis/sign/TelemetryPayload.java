// Copyright (c) 2026 TPT Solutions
// SPDX-License-Identifier: MIT OR Apache-2.0
package tpt.pyxis.sign;

import java.security.MessageDigest;

import tpt.pyxis.Pyxis;

/**
 * Builds signed UTP documents from accepted fixes, and verifies Ed25519 signatures. Signing and
 * verification both go through the pyxis-core code over the bridge, so the device and the ingest
 * service use the same implementation.
 *
 * <p>Placeholders, to be replaced when the source has them: the mock source has no HDOP, so the
 * caller's HDOP is fixed at {@link #HDOP_PLACEHOLDER}; there is no spoofing scorer on the device
 * yet, so the caller passes its score (0.0 for now).
 */
public final class TelemetryPayload {

    /** HDOP used until the source reports one. */
    public static final double HDOP_PLACEHOLDER = 1.0;

    private static final int DEVICE_ID_HASH_BYTES = 12;

    private TelemetryPayload() {
    }

    /**
     * A stable device id derived from the public key: "android-" and 24 lowercase hex characters
     * of SHA-256(public key). It needs no storage, and it changes only when the key changes.
     */
    public static String deviceIdFor(DeviceSigner signer) throws Exception {
        byte[] digest = MessageDigest.getInstance("SHA-256").digest(signer.publicKey());
        StringBuilder sb = new StringBuilder("android-");
        for (int i = 0; i < DEVICE_ID_HASH_BYTES; i++) {
            sb.append(String.format("%02x", digest[i] & 0xFF));
        }
        return sb.toString();
    }

    /**
     * The signed UTP JSON for one accepted fix.
     *
     * @param qfLraPassed the device's QF_LRA result for this fix (true for accepted fixes)
     */
    public static byte[] build(DeviceSigner signer, String deviceId, Pyxis.Sample fix,
                               double headingDeg, boolean qfLraPassed, double spoofingRiskScore) throws Exception {
        Pyxis.Utp doc = new Pyxis.Utp(
                deviceId,
                Pyxis.DEVICE_MOBILE_ANDROID,
                fix.timestampMs,
                fix.lat,
                fix.lon,
                fix.altM,
                HDOP_PLACEHOLDER,
                fix.speedMs,
                headingDeg,
                fix.accelMs2,
                qfLraPassed,
                spoofingRiskScore);
        byte[] input = Pyxis.signingInput(doc);
        byte[] signature = signer.sign(input);
        return Pyxis.encodeSigned(doc, signature);
    }

    /**
     * Verifies an Ed25519 signature over {@code signingInput} with a raw 32-byte public key.
     * Returns false for any malformed input, not only for a bad signature.
     */
    public static boolean verify(byte[] rawPublicKey, byte[] signingInput, byte[] signature) {
        return Pyxis.ed25519Verify(rawPublicKey, signingInput, signature);
    }
}
