// Copyright (c) 2026 TPT Solutions
// SPDX-License-Identifier: MIT OR Apache-2.0
package tpt.pyxis.sign;

import java.io.File;
import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.util.Arrays;
import java.util.regex.Pattern;

import tpt.pyxis.Pyxis;
import tpt.pyxis.log.OfflineLog;
import tpt.pyxis.sensor.MockGnssSource;

/**
 * Checks for the signed UTP path: the signing input, the signature over it, the signed document,
 * tamper detection, and storing the payload in the offline log. Runs with any {@link DeviceSigner}:
 * the host uses {@link SoftwareSigner}, the device uses the Keystore key.
 */
public final class UtpCheck {

    private static final Pattern DEVICE_ID = Pattern.compile("android-[0-9a-f]{24}");
    private static final String SIGNATURE_KEY = "\"signature\":\"";

    private UtpCheck() {
    }

    /** Prints one line per check and returns the number that failed. */
    public static int run(DeviceSigner signer, File scratch) throws Exception {
        int failures = 0;

        String deviceId = TelemetryPayload.deviceIdFor(signer);
        failures += report("device id is android- plus 24 hex characters", DEVICE_ID.matcher(deviceId).matches());

        MockGnssSource source = new MockGnssSource(0, 1_765_843_200_000L);
        Pyxis.Sample fix = source.next();
        Pyxis.Sample next = source.next();
        byte[] payload = TelemetryPayload.build(signer, deviceId, fix, 90.0, true, 0.0);
        String text = new String(payload, StandardCharsets.UTF_8);

        failures += report("payload is a UTP document for mobile_android",
                text.startsWith("{") && text.endsWith("}") && text.contains("\"device_type\":\"mobile_android\""));

        byte[] signature = extractSignature(text);
        failures += report("payload carries a 128-character hex signature", signature != null);

        Pyxis.Utp doc = utpFor(deviceId, fix);
        byte[] input = Pyxis.signingInput(doc);
        failures += report("signing input omits the signature member",
                !new String(input, StandardCharsets.UTF_8).contains("\"signature\""));

        boolean verifies = signature != null && TelemetryPayload.verify(signer.publicKey(), input, signature);
        failures += report("signature verifies over the signing input", verifies);

        byte[] otherInput = Pyxis.signingInput(utpFor(deviceId, next));
        failures += report("signature does not verify for a different fix",
                signature != null && !TelemetryPayload.verify(signer.publicKey(), otherInput, signature));

        byte[] wrongKey = new SoftwareSigner().publicKey();
        failures += report("signature does not verify under another key",
                signature != null && !TelemetryPayload.verify(wrongKey, input, signature));

        Pyxis.Utp badId = new Pyxis.Utp("has a space", Pyxis.DEVICE_MOBILE_ANDROID, 0L, 0, 0, 0, 1, 0, 0, 0, true, 0);
        boolean rejectsBadId;
        try {
            Pyxis.signingInput(badId);
            rejectsBadId = false;
        } catch (IllegalArgumentException expected) {
            rejectsBadId = true;
        }
        failures += report("invalid device id is refused, not signed", rejectsBadId);

        failures += storeInLog(scratch, payload);
        return failures;
    }

    private static Pyxis.Utp utpFor(String deviceId, Pyxis.Sample fix) {
        return new Pyxis.Utp(deviceId, Pyxis.DEVICE_MOBILE_ANDROID, fix.timestampMs, fix.lat, fix.lon, fix.altM,
                TelemetryPayload.HDOP_PLACEHOLDER, fix.speedMs, 90.0, fix.accelMs2, true, 0.0);
    }

    /** The 64-byte signature in a signed document, or null if it is missing or malformed. */
    static byte[] extractSignature(String text) {
        int start = text.indexOf(SIGNATURE_KEY);
        if (start < 0) {
            return null;
        }
        int hexStart = start + SIGNATURE_KEY.length();
        if (text.length() < hexStart + 128) {
            return null;
        }
        String hex = text.substring(hexStart, hexStart + 128);
        byte[] out = new byte[64];
        for (int i = 0; i < 64; i++) {
            int hi = Character.digit(hex.charAt(2 * i), 16);
            int lo = Character.digit(hex.charAt(2 * i + 1), 16);
            if (hi < 0 || lo < 0) {
                return null;
            }
            out[i] = (byte) ((hi << 4) | lo);
        }
        return out;
    }

    private static int storeInLog(File scratch, byte[] payload) throws IOException {
        File dir = new File(scratch, "utp-log-check");
        deleteTree(dir);
        OfflineLog log = new OfflineLog(dir, OfflineLog.DEFAULT_SEGMENT_MAX_BYTES);
        log.append(payload);
        log.close();
        log = new OfflineLog(dir, OfflineLog.DEFAULT_SEGMENT_MAX_BYTES);
        boolean same = log.read(0, 1).size() == 1 && Arrays.equals(log.read(0, 1).get(0).payload, payload);
        log.close();
        deleteTree(dir);
        return report("signed payload survives the offline log", same);
    }

    private static int report(String name, boolean passed) {
        System.out.println((passed ? "PASS  " : "FAIL  ") + name);
        return passed ? 0 : 1;
    }

    private static void deleteTree(File f) {
        File[] children = f.listFiles();
        if (children != null) {
            for (File c : children) {
                deleteTree(c);
            }
        }
        f.delete();
    }
}
