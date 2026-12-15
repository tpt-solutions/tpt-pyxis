// Copyright (c) 2026 TPT Solutions
// SPDX-License-Identifier: MIT OR Apache-2.0
package tpt.pyxis.log;

import java.io.File;
import java.io.IOException;
import java.io.RandomAccessFile;
import java.util.Arrays;
import java.util.List;

/**
 * Checks for {@link OfflineLog}: round trip across segments, reopen, torn and corrupt tails,
 * and damage in an earlier segment. Runs on the host JVM and on the device. Needs a writable
 * scratch directory.
 */
public final class OfflineLogCheck {

    private static final int RECORDS = 300;
    private static final long SEGMENT_BYTES = 4096;

    private OfflineLogCheck() {
    }

    /** Runs every check under {@code scratch}, prints one line per check, returns the failure count. */
    public static int run(File scratch) {
        int failures = 0;
        File base = new File(scratch, "offline-log-check");
        deleteTree(base);
        try {
            failures += roundTrip(new File(base, "a"));
            failures += tornAndCorruptTail(new File(base, "a"));
            failures += damagedEarlierSegment(new File(base, "b"));
        } catch (IOException e) {
            System.out.println("FAIL  offline log threw: " + e);
            failures++;
        } finally {
            deleteTree(base);
        }
        return failures;
    }

    private static int roundTrip(File dir) throws IOException {
        int failures = 0;
        OfflineLog log = new OfflineLog(dir, SEGMENT_BYTES);
        boolean offsetsOk = true;
        for (int i = 0; i < RECORDS; i++) {
            offsetsOk &= log.append(payload(i)) == i;
        }
        log.close();
        failures += report("append returns consecutive offsets", offsetsOk);

        int segments = dir.listFiles().length;
        failures += report("log rolled into several segments (" + segments + ")", segments > 1);

        log = new OfflineLog(dir, SEGMENT_BYTES);
        boolean sameCount = log.nextOffset() == RECORDS;
        failures += report("reopen sees all " + RECORDS + " records", sameCount);

        List<OfflineLog.Entry> all = log.read(0, RECORDS + 10);
        boolean allMatch = all.size() == RECORDS;
        for (int i = 0; allMatch && i < RECORDS; i++) {
            allMatch = all.get(i).offset == i && Arrays.equals(all.get(i).payload, payload(i));
        }
        failures += report("read back every record across segments, in order", allMatch);

        List<OfflineLog.Entry> middle = log.read(250, 100);
        boolean middleOk = middle.size() == 50 && middle.get(0).offset == 250
                && Arrays.equals(middle.get(0).payload, payload(250))
                && Arrays.equals(middle.get(49).payload, payload(299));
        failures += report("read from offset 250 returns the last 50 records", middleOk);
        log.close();
        return failures;
    }

    private static int tornAndCorruptTail(File dir) throws IOException {
        int failures = 0;

        // A partial header at the end is a torn write: it must be cut off on reopen.
        File last = lastSegment(dir);
        long before = last.length();
        try (RandomAccessFile raf = new RandomAccessFile(last, "rw")) {
            raf.seek(before);
            raf.write(new byte[] {1, 2, 3});
        }
        OfflineLog log = new OfflineLog(dir, SEGMENT_BYTES);
        failures += report("torn tail cut off on reopen", log.nextOffset() == RECORDS && last.length() == before);

        // Corrupt the last byte of the last record: that record is dropped on reopen.
        try (RandomAccessFile raf = new RandomAccessFile(last, "rw")) {
            raf.seek(last.length() - 1);
            int b = raf.read();
            raf.seek(last.length() - 1);
            raf.write(b ^ 0xFF);
        }
        log.close();
        log = new OfflineLog(dir, SEGMENT_BYTES);
        failures += report("CRC-damaged last record dropped on reopen", log.nextOffset() == RECORDS - 1);

        // The log keeps working after recovery, and the next offset is reused.
        long offset = log.append(payload(12345));
        failures += report("append after recovery continues at the next offset", offset == RECORDS - 1);
        log.close();
        return failures;
    }

    private static int damagedEarlierSegment(File dir) throws IOException {
        OfflineLog log = new OfflineLog(dir, SEGMENT_BYTES);
        for (int i = 0; i < 100; i++) {
            log.append(payload(i));
        }
        log.close();

        File first = firstSegment(dir);
        try (RandomAccessFile raf = new RandomAccessFile(first, "rw")) {
            raf.seek(OfflineLog.HEADER_LEN);
            int b = raf.read();
            raf.seek(OfflineLog.HEADER_LEN);
            raf.write(b ^ 0xFF);
        }
        boolean refused;
        try {
            new OfflineLog(dir, SEGMENT_BYTES).close();
            refused = false;
        } catch (IOException expected) {
            refused = true;
        }
        return report("damage in an earlier segment is refused, not repaired", refused);
    }

    /** Deterministic payloads of varying size (0 to 499 bytes). */
    private static byte[] payload(int i) {
        byte[] p = new byte[(i * 37) % 500];
        Arrays.fill(p, (byte) (i & 0xFF));
        return p;
    }

    private static File lastSegment(File dir) {
        return segmentsSorted(dir)[segmentsSorted(dir).length - 1];
    }

    private static File firstSegment(File dir) {
        return segmentsSorted(dir)[0];
    }

    private static File[] segmentsSorted(File dir) {
        File[] files = dir.listFiles((d, name) -> name.endsWith(".seg"));
        Arrays.sort(files);
        return files;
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
