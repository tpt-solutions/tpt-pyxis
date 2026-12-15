// Copyright (c) 2026 TPT Solutions
// SPDX-License-Identifier: MIT OR Apache-2.0
package tpt.pyxis.sign;

import java.io.File;
import java.io.FileOutputStream;
import java.io.IOException;
import java.io.OutputStream;
import java.nio.charset.StandardCharsets;

/**
 * Enrolment stub. In Phase 0 the device writes a request file that an operator copies into the
 * ingest registry (a text file, one "device_id  public_key_hex" line per key; see
 * crates/pyxis-ingest/src/registry.rs). There is no enrolment API yet, so nothing is sent to a
 * server and nothing is trusted until an operator adds the line.
 *
 * No Android dependency.
 */
public final class Enrolment {

    /** File name of the request, inside the directory given to {@link #writeRequest}. */
    public static final String REQUEST_FILE_NAME = "enrolment-request.txt";

    private static final char[] HEX = "0123456789abcdef".toCharArray();

    private Enrolment() {
    }

    /**
     * The registry line for this device's key: the device id, two spaces, and the 64-character
     * lower-case hex of the raw public key.
     */
    public static String registryLine(DeviceSigner signer) throws Exception {
        return TelemetryPayload.deviceIdFor(signer) + "  " + hex(signer.publicKey());
    }

    /**
     * Writes the request file into {@code dir} (created if needed) and returns it. The file is
     * written through a temporary name and renamed, so a crash cannot leave half a line.
     */
    public static File writeRequest(File dir, DeviceSigner signer) throws Exception {
        if (!dir.isDirectory() && !dir.mkdirs()) {
            throw new IOException("cannot create " + dir);
        }
        String body = "# Pyxis enrolment request. Copy the line below into the ingest registry.\n"
                + "# Phase 0: manual. Nothing is trusted until the line is in the registry.\n"
                + registryLine(signer) + "\n";
        File target = new File(dir, REQUEST_FILE_NAME);
        File tmp = new File(dir, REQUEST_FILE_NAME + ".tmp");
        try (OutputStream out = new FileOutputStream(tmp)) {
            out.write(body.getBytes(StandardCharsets.US_ASCII));
            out.flush();
            ((FileOutputStream) out).getFD().sync();
        }
        if (!tmp.renameTo(target)) {
            if (!target.delete() || !tmp.renameTo(target)) {
                throw new IOException("cannot replace " + target);
            }
        }
        return target;
    }

    public static String hex(byte[] bytes) {
        char[] out = new char[bytes.length * 2];
        for (int i = 0; i < bytes.length; i++) {
            int b = bytes[i] & 0xFF;
            out[2 * i] = HEX[b >>> 4];
            out[2 * i + 1] = HEX[b & 0x0F];
        }
        return new String(out);
    }
}
