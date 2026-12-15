// Copyright (c) 2026 TPT Solutions
// SPDX-License-Identifier: MIT OR Apache-2.0
package tpt.pyxis;

/**
 * Java wrapper over the pyxis C ABI (mobile/include/pyxis.h).
 *
 * Uses the Android platform API only (java.lang here). No AndroidX, no Kotlin runtime.
 * The native methods are implemented in mobile/android/native/pyxis_jni.c.
 */
public final class Pyxis {

    /** Expected pyxis C ABI version. Must equal the value of pyxis_abi_version() (ABI_VERSION in pyxis-core). */
    public static final int EXPECTED_ABI_VERSION = 3;

    /** A sample was accepted by the QF_LRA checks. */
    public static final int ACCEPTED = 0;

    /** A required sample was null. */
    public static final int ERR_NULL = -1;

    /** Largest UTP document the bridge will produce (the core's input limit). */
    public static final int MAX_UTP_LEN = 4096;

    /** Device type codes for {@link Utp#deviceType}. */
    public static final int DEVICE_MOBILE_IOS = 0;
    public static final int DEVICE_MOBILE_ANDROID = 1;
    public static final int DEVICE_ESP32_TRACKER = 2;

    static {
        System.loadLibrary("pyxis_jni");
        int found = abiVersion();
        if (found != EXPECTED_ABI_VERSION) {
            throw new UnsatisfiedLinkError(
                    "pyxis ABI mismatch: expected " + EXPECTED_ABI_VERSION + ", native library has " + found);
        }
    }

    private Pyxis() {
    }

    /** One telemetry sample. Mirrors PyxisSample in pyxis.h. */
    public static final class Sample {
        /** UTC milliseconds. */
        public final long timestampMs;
        /** Latitude, degrees. */
        public final double lat;
        /** Longitude, degrees. */
        public final double lon;
        /** Altitude, metres. */
        public final double altM;
        /** Speed, m/s. */
        public final double speedMs;
        /** Acceleration, m/s^2. */
        public final double accelMs2;

        public Sample(long timestampMs, double lat, double lon, double altM, double speedMs, double accelMs2) {
            this.timestampMs = timestampMs;
            this.lat = lat;
            this.lon = lon;
            this.altM = altM;
            this.speedMs = speedMs;
            this.accelMs2 = accelMs2;
        }
    }

    /**
     * One UTP document without its signature. Mirrors PyxisUtp in pyxis.h. Read by name from
     * native code, so the field names must not change.
     */
    public static final class Utp {
        /** 1 to 64 characters from [A-Za-z0-9_:-]. */
        public final String deviceId;
        /** One of the DEVICE_* constants. */
        public final int deviceType;
        /** UTC milliseconds. */
        public final long timestampUtc;
        public final double lat;
        public final double lon;
        public final double altM;
        /** Horizontal dilution of precision. */
        public final double hdop;
        public final double speedMs;
        /** Heading, degrees true. */
        public final double headingDeg;
        public final double accelMs2;
        /** True if the device's own QF_LRA checks passed. */
        public final boolean qfLraPassed;
        /** Spoofing risk in [0, 1]. */
        public final double spoofingRiskScore;

        public Utp(String deviceId, int deviceType, long timestampUtc, double lat, double lon, double altM,
                   double hdop, double speedMs, double headingDeg, double accelMs2,
                   boolean qfLraPassed, double spoofingRiskScore) {
            this.deviceId = deviceId;
            this.deviceType = deviceType;
            this.timestampUtc = timestampUtc;
            this.lat = lat;
            this.lon = lon;
            this.altM = altM;
            this.hdop = hdop;
            this.speedMs = speedMs;
            this.headingDeg = headingDeg;
            this.accelMs2 = accelMs2;
            this.qfLraPassed = qfLraPassed;
            this.spoofingRiskScore = spoofingRiskScore;
        }
    }

    /** Returns the native ABI version. */
    public static native int abiVersion();

    /** Haversine distance in metres. */
    public static native double haversineM(double lat1, double lon1, double lat2, double lon2);

    /** Vincenty distance in metres. Returns a negative value if the iteration does not converge. */
    public static native double vincentyM(double lat1, double lon1, double lat2, double lon2);

    /**
     * Checks one sample against the default QF_LRA limits.
     *
     * @return a reason code, where {@link #ACCEPTED} means accepted, or {@link #ERR_NULL} if sample is null
     */
    public static native int checkSample(Sample sample);

    /**
     * Checks the transition from prev to next with the default limits. prev may be null.
     *
     * @return a reason code, where {@link #ACCEPTED} means accepted, or {@link #ERR_NULL} if next is null
     */
    public static native int checkTransition(Sample prev, Sample next);

    /**
     * The bytes a device signs for this document: the canonical UTP JSON without its signature.
     *
     * @throws IllegalArgumentException if the document is invalid (device id, device type,
     *         a non-finite number)
     */
    public static byte[] signingInput(Utp doc) {
        byte[] out = new byte[MAX_UTP_LEN];
        int n = utpSigningInputNative(doc, out);
        if (n < 0) {
            throw new IllegalArgumentException("invalid UTP document (error " + n + ")");
        }
        return java.util.Arrays.copyOf(out, n);
    }

    /**
     * The signed UTP JSON document.
     *
     * @param signature the 64-byte Ed25519 signature of {@link #signingInput(Utp)} for this document
     * @throws IllegalArgumentException if the document or signature is invalid
     */
    public static byte[] encodeSigned(Utp doc, byte[] signature) {
        if (signature == null || signature.length != 64) {
            throw new IllegalArgumentException("signature must be 64 bytes");
        }
        byte[] hex = hexLower(signature);
        byte[] out = new byte[MAX_UTP_LEN];
        int n = utpEncodeSignedNative(doc, hex, out);
        if (n < 0) {
            throw new IllegalArgumentException("invalid UTP document (error " + n + ")");
        }
        return java.util.Arrays.copyOf(out, n);
    }

    private static byte[] hexLower(byte[] bytes) {
        final char[] digits = "0123456789abcdef".toCharArray();
        byte[] out = new byte[bytes.length * 2];
        for (int i = 0; i < bytes.length; i++) {
            int v = bytes[i] & 0xFF;
            out[2 * i] = (byte) digits[v >>> 4];
            out[2 * i + 1] = (byte) digits[v & 0x0F];
        }
        return out;
    }

    /**
     * The Ed25519 public key (32 bytes) for a 32-byte seed. The seed is not kept; the caller
     * owns it and should wipe it after use.
     */
    public static byte[] ed25519PublicKey(byte[] seed) {
        requireLength(seed, 32, "seed");
        byte[] out = new byte[32];
        int rc = ed25519PublicKeyNative(seed, out);
        if (rc != 0) {
            throw new IllegalStateException("ed25519 public key failed (error " + rc + ")");
        }
        return out;
    }

    /** The 64-byte Ed25519 signature of {@code message} under a 32-byte seed. */
    public static byte[] ed25519Sign(byte[] seed, byte[] message) {
        requireLength(seed, 32, "seed");
        byte[] out = new byte[64];
        int rc = ed25519SignNative(seed, message, out);
        if (rc != 0) {
            throw new IllegalStateException("ed25519 sign failed (error " + rc + ")");
        }
        return out;
    }

    /** Strict Ed25519 verification. False for a bad signature or for malformed inputs. */
    public static boolean ed25519Verify(byte[] publicKey, byte[] message, byte[] signature) {
        if (publicKey == null || message == null || signature == null
                || publicKey.length != 32 || signature.length != 64) {
            return false;
        }
        return ed25519VerifyNative(publicKey, message, signature) == 1;
    }

    private static void requireLength(byte[] b, int len, String what) {
        if (b == null || b.length != len) {
            throw new IllegalArgumentException(what + " must be " + len + " bytes");
        }
    }

    private static native int ed25519PublicKeyNative(byte[] seed, byte[] outPublic);

    private static native int ed25519SignNative(byte[] seed, byte[] message, byte[] outSig);

    private static native int ed25519VerifyNative(byte[] publicKey, byte[] message, byte[] signature);

    private static native int utpSigningInputNative(Utp doc, byte[] out);

    private static native int utpEncodeSignedNative(Utp doc, byte[] signatureHex, byte[] out);
}
