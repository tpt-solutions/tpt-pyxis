// Copyright (c) 2026 TPT Solutions
// SPDX-License-Identifier: MIT OR Apache-2.0
package tpt.pyxis.log;

import java.io.BufferedInputStream;
import java.io.Closeable;
import java.io.File;
import java.io.FileInputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.RandomAccessFile;
import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.nio.channels.FileChannel;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.Collections;
import java.util.List;
import java.util.zip.CRC32;

/**
 * Append-only offline buffer for telemetry, in the same on-disk format as the broker's log
 * (pyxis-broker, {@code log.rs}), so the two can read each other's files.
 *
 * <p>Layout: {@code <dir>/<base offset, 20 digits>.seg}. Each record is
 * {@code [len: u32 LE][crc32: u32 LE][payload]}, where the CRC-32 covers the length bytes and
 * the payload. Offsets are record indices from 0 and are not stored in the file.
 *
 * <p>Recovery: on open, the last segment is scanned, and a torn or corrupt tail is cut off.
 * Damage in an earlier segment is an error, because a crash can only tear the segment being
 * written.
 *
 * <p>Every append is fsynced before it returns. Not thread-safe: use from one thread.
 */
public final class OfflineLog implements Closeable {

    /** Bytes before each payload. */
    public static final int HEADER_LEN = 8;
    /** Largest payload accepted, in bytes. Matches the broker. */
    public static final int MAX_RECORD_LEN = 16 * 1024 * 1024;
    /** Default roll size. Smaller than the broker's 64 MiB, which suits a phone. */
    public static final long DEFAULT_SEGMENT_MAX_BYTES = 4L * 1024 * 1024;

    private static final String SUFFIX = ".seg";

    /** A payload read back, with its offset in the log. */
    public static final class Entry {
        public final long offset;
        public final byte[] payload;

        Entry(long offset, byte[] payload) {
            this.offset = offset;
            this.payload = payload;
        }
    }

    private static final class Segment {
        final long base;
        long count;
        long bytes;

        Segment(long base) {
            this.base = base;
        }
    }

    private final File dir;
    private final long segmentMaxBytes;
    private final List<Segment> segments = new ArrayList<>();
    private RandomAccessFile active;
    private long nextOffset;

    /**
     * Opens or creates the log in {@code dir}, recovering from a torn tail if needed.
     *
     * @param segmentMaxBytes roll to a new segment once the active one would exceed this size
     */
    public OfflineLog(File dir, long segmentMaxBytes) throws IOException {
        if (segmentMaxBytes < HEADER_LEN + 1) {
            throw new IllegalArgumentException("segmentMaxBytes too small");
        }
        if (!dir.isDirectory() && !dir.mkdirs()) {
            throw new IOException("cannot create " + dir);
        }
        this.dir = dir;
        this.segmentMaxBytes = segmentMaxBytes;

        List<Long> bases = new ArrayList<>();
        File[] files = dir.listFiles();
        if (files != null) {
            for (File f : files) {
                Long base = parseSegmentName(f.getName());
                if (base != null) {
                    bases.add(base);
                }
            }
        }
        Collections.sort(bases);

        long expectedBase = 0;
        for (int i = 0; i < bases.size(); i++) {
            long base = bases.get(i);
            if (base != expectedBase) {
                throw new IOException("gap in log: segment " + base + " follows records up to " + expectedBase);
            }
            boolean last = i == bases.size() - 1;
            Segment seg = new Segment(base);
            scan(seg, last);
            segments.add(seg);
            expectedBase = base + seg.count;
        }
        nextOffset = expectedBase;

        if (segments.isEmpty()) {
            segments.add(new Segment(0));
        }
        Segment tail = segments.get(segments.size() - 1);
        active = new RandomAccessFile(segmentFile(tail.base), "rw");
        active.seek(tail.bytes);
    }

    /** Offset the next append will get. Equal to the number of records stored. */
    public long nextOffset() {
        return nextOffset;
    }

    /**
     * Appends one payload and fsyncs it.
     *
     * @return the record's offset
     */
    public long append(byte[] payload) throws IOException {
        if (payload.length > MAX_RECORD_LEN) {
            throw new IllegalArgumentException("payload too large: " + payload.length);
        }
        Segment tail = segments.get(segments.size() - 1);
        long recordBytes = HEADER_LEN + payload.length;
        if (tail.count > 0 && tail.bytes + recordBytes > segmentMaxBytes) {
            roll();
            tail = segments.get(segments.size() - 1);
        }

        byte[] lenBytes = le32(payload.length);
        CRC32 crc = new CRC32();
        crc.update(lenBytes);
        crc.update(payload);

        ByteBuffer buf = ByteBuffer.allocate((int) recordBytes).order(ByteOrder.LITTLE_ENDIAN);
        buf.put(lenBytes);
        buf.putInt((int) crc.getValue());
        buf.put(payload);
        buf.flip();

        FileChannel ch = active.getChannel();
        while (buf.hasRemaining()) {
            ch.write(buf);
        }
        ch.force(true);

        tail.count++;
        tail.bytes += recordBytes;
        return nextOffset++;
    }

    /**
     * Reads up to {@code max} records starting at {@code from}. Returns fewer if the log ends
     * first, and an empty list if {@code from} is at or past the end.
     */
    public List<Entry> read(long from, int max) throws IOException {
        List<Entry> out = new ArrayList<>();
        if (max <= 0) {
            return out;
        }
        for (Segment seg : segments) {
            if (seg.base + seg.count <= from) {
                continue;
            }
            try (InputStream in = new BufferedInputStream(new FileInputStream(segmentFile(seg.base)))) {
                long index = seg.base;
                while (index < seg.base + seg.count && out.size() < max) {
                    byte[] payload = readRecord(in);
                    if (payload == null) {
                        throw new IOException("segment " + seg.base + " changed under the reader");
                    }
                    if (index >= from) {
                        out.add(new Entry(index, payload));
                    }
                    index++;
                }
            }
            if (out.size() >= max) {
                break;
            }
        }
        return out;
    }

    @Override
    public void close() throws IOException {
        if (active != null) {
            active.close();
            active = null;
        }
    }

    private void roll() throws IOException {
        active.getChannel().force(true);
        active.close();
        long base = nextOffset;
        File file = segmentFile(base);
        if (file.exists()) {
            throw new IOException("segment already exists: " + file);
        }
        segments.add(new Segment(base));
        active = new RandomAccessFile(file, "rw");
    }

    /**
     * Counts the valid records in a segment. For the last segment, a torn or corrupt tail is
     * truncated; for any other segment it is an error.
     */
    private void scan(Segment seg, boolean last) throws IOException {
        File file = segmentFile(seg.base);
        long validBytes = 0;
        long validCount = 0;
        boolean damaged = false;
        try (InputStream in = new BufferedInputStream(new FileInputStream(file))) {
            while (true) {
                byte[] header = new byte[HEADER_LEN];
                int got = readFully(in, header);
                if (got == 0) {
                    break;
                }
                if (got < HEADER_LEN) {
                    damaged = true;
                    break;
                }
                byte[] lenBytes = Arrays.copyOfRange(header, 0, 4);
                int len = ByteBuffer.wrap(lenBytes).order(ByteOrder.LITTLE_ENDIAN).getInt();
                int crc = ByteBuffer.wrap(header, 4, 4).order(ByteOrder.LITTLE_ENDIAN).getInt();
                if (len < 0 || len > MAX_RECORD_LEN) {
                    damaged = true;
                    break;
                }
                byte[] payload = new byte[len];
                if (readFully(in, payload) < len) {
                    damaged = true;
                    break;
                }
                if (recordCrc(lenBytes, payload) != (crc & 0xFFFFFFFFL)) {
                    damaged = true;
                    break;
                }
                validCount++;
                validBytes += HEADER_LEN + len;
            }
        }

        if (damaged) {
            if (!last) {
                throw new IOException("damaged record in segment " + seg.base + " (not the last segment)");
            }
            try (RandomAccessFile raf = new RandomAccessFile(file, "rw")) {
                raf.setLength(validBytes);
            }
        }
        seg.count = validCount;
        seg.bytes = validBytes;
    }

    /** Reads one record from a stream, or returns null if it is damaged or missing. */
    private static byte[] readRecord(InputStream in) throws IOException {
        byte[] header = new byte[HEADER_LEN];
        if (readFully(in, header) < HEADER_LEN) {
            return null;
        }
        byte[] lenBytes = Arrays.copyOfRange(header, 0, 4);
        int len = ByteBuffer.wrap(lenBytes).order(ByteOrder.LITTLE_ENDIAN).getInt();
        int crc = ByteBuffer.wrap(header, 4, 4).order(ByteOrder.LITTLE_ENDIAN).getInt();
        if (len < 0 || len > MAX_RECORD_LEN) {
            return null;
        }
        byte[] payload = new byte[len];
        if (readFully(in, payload) < len) {
            return null;
        }
        if (recordCrc(lenBytes, payload) != (crc & 0xFFFFFFFFL)) {
            return null;
        }
        return payload;
    }

    /** Reads until the buffer is full or the stream ends. Returns the number of bytes read. */
    private static int readFully(InputStream in, byte[] buf) throws IOException {
        int got = 0;
        while (got < buf.length) {
            int n = in.read(buf, got, buf.length - got);
            if (n < 0) {
                break;
            }
            got += n;
        }
        return got;
    }

    private static long recordCrc(byte[] lenBytes, byte[] payload) {
        CRC32 crc = new CRC32();
        crc.update(lenBytes);
        crc.update(payload);
        return crc.getValue();
    }

    private static byte[] le32(int v) {
        return ByteBuffer.allocate(4).order(ByteOrder.LITTLE_ENDIAN).putInt(v).array();
    }

    private File segmentFile(long base) {
        return new File(dir, segmentName(base));
    }

    static String segmentName(long base) {
        String digits = Long.toString(base);
        StringBuilder sb = new StringBuilder(20 + SUFFIX.length());
        for (int i = digits.length(); i < 20; i++) {
            sb.append('0');
        }
        return sb.append(digits).append(SUFFIX).toString();
    }

    /** Parses "00000000000000000042.seg" to 42. Returns null for any other name. */
    static Long parseSegmentName(String name) {
        if (!name.endsWith(SUFFIX)) {
            return null;
        }
        String digits = name.substring(0, name.length() - SUFFIX.length());
        if (digits.length() != 20) {
            return null;
        }
        for (int i = 0; i < digits.length(); i++) {
            if (digits.charAt(i) < '0' || digits.charAt(i) > '9') {
                return null;
            }
        }
        try {
            return Long.parseLong(digits);
        } catch (NumberFormatException e) {
            return null;
        }
    }
}
