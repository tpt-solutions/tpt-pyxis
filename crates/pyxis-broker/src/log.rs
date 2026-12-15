// Copyright (c) 2026 TPT Solutions
// SPDX-License-Identifier: MIT OR Apache-2.0
//! Append-only segmented log for one topic.
//!
//! On-disk layout: `<topic dir>/<base offset, 20 digits>.seg`. Each record is
//! `[len: u32 LE][crc32: u32 LE][payload]`, where the CRC covers the length bytes
//! and the payload. Offsets are record indices, starting at 0, and are not stored:
//! a record's offset is its segment's base plus its position in that segment.
//!
//! **Crash recovery.** On open, the last segment is scanned. A torn or corrupt
//! tail (a truncated record or a CRC mismatch) is cut off, and the file is
//! truncated to the last valid record. Damage in any earlier segment is an error,
//! because a crash can only tear the segment being written.

use crate::crc32::Crc32;
use crate::BrokerError;
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufReader, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

/// Bytes before each payload.
pub const HEADER_LEN: u64 = 8;
/// Largest payload accepted, in bytes.
pub const MAX_RECORD_LEN: usize = 16 * 1024 * 1024;

/// When to call `fsync` after an append.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FsyncPolicy {
    /// After every append. Durable, slowest.
    Always,
    /// After every `n` appends.
    EveryN(u32),
    /// Only when a segment is rolled or `flush` is called.
    Never,
}

/// Which old segments are kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Retention {
    /// Keep everything.
    KeepAll,
    /// Keep at most this many segments (the active one included). Older segments are deleted.
    MaxSegments(usize),
}

/// Log tuning.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LogConfig {
    /// Roll to a new segment once the active one would exceed this size.
    pub segment_max_bytes: u64,
    /// Durability policy.
    pub fsync: FsyncPolicy,
    /// Segment retention.
    pub retention: Retention,
}

impl Default for LogConfig {
    fn default() -> Self {
        LogConfig {
            segment_max_bytes: 64 * 1024 * 1024,
            fsync: FsyncPolicy::Always,
            retention: Retention::KeepAll,
        }
    }
}

/// One record read back from the log.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Record {
    /// Offset of the record within the topic.
    pub offset: u64,
    /// Payload bytes.
    pub payload: Vec<u8>,
}

#[derive(Debug)]
struct Segment {
    base: u64,
    path: PathBuf,
    /// Byte position of each record's header, indexed by record number in this segment.
    positions: Vec<u64>,
    /// Valid bytes in the file.
    len: u64,
}

impl Segment {
    fn end(&self) -> u64 {
        self.base + self.positions.len() as u64
    }
}

/// A single topic's log.
#[derive(Debug)]
pub struct Log {
    dir: PathBuf,
    cfg: LogConfig,
    segments: Vec<Segment>,
    active: Option<File>,
    unsynced: u32,
}

fn segment_name(base: u64) -> String {
    std::format!("{base:020}.seg")
}

fn parse_segment_name(name: &str) -> Option<u64> {
    let stem = name.strip_suffix(".seg")?;
    if stem.len() != 20 || !stem.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    stem.parse().ok()
}

/// Fill `buf` as far as possible. Returns the number of bytes read (less than `buf.len()` only at EOF).
fn read_full<R: Read>(r: &mut R, buf: &mut [u8]) -> io::Result<usize> {
    let mut got = 0;
    while got < buf.len() {
        match r.read(&mut buf[got..]) {
            Ok(0) => break,
            Ok(n) => got += n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(got)
}

fn record_crc(len_bytes: &[u8; 4], payload: &[u8]) -> u32 {
    let mut c = Crc32::new();
    c.update(len_bytes);
    c.update(payload);
    c.finish()
}

/// Scan a segment. Returns record positions, the valid byte length, and whether
/// a damaged tail was found after the valid records.
fn scan(path: &Path) -> Result<(Vec<u64>, u64, bool), BrokerError> {
    let mut r = BufReader::new(File::open(path)?);
    let mut positions = Vec::new();
    let mut pos = 0u64;
    loop {
        let mut header = [0u8; 8];
        let got = read_full(&mut r, &mut header)?;
        if got == 0 {
            return Ok((positions, pos, false));
        }
        if got < header.len() {
            return Ok((positions, pos, true));
        }
        let len_bytes = [header[0], header[1], header[2], header[3]];
        let len = u32::from_le_bytes(len_bytes) as usize;
        let crc = u32::from_le_bytes([header[4], header[5], header[6], header[7]]);
        if len > MAX_RECORD_LEN {
            return Ok((positions, pos, true));
        }
        let mut payload = vec![0u8; len];
        if read_full(&mut r, &mut payload)? < len {
            return Ok((positions, pos, true));
        }
        if record_crc(&len_bytes, &payload) != crc {
            return Ok((positions, pos, true));
        }
        positions.push(pos);
        pos += HEADER_LEN + len as u64;
    }
}

impl Log {
    /// Open or create the log in `dir`, recovering from a torn tail if necessary.
    pub fn open(dir: &Path, cfg: LogConfig) -> Result<Log, BrokerError> {
        fs::create_dir_all(dir)?;
        let mut bases = Vec::new();
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            if let Some(base) = entry.file_name().to_str().and_then(parse_segment_name) {
                bases.push(base);
            }
        }
        bases.sort_unstable();

        let mut segments: Vec<Segment> = Vec::with_capacity(bases.len());
        let count = bases.len();
        for (i, base) in bases.into_iter().enumerate() {
            if let Some(prev) = segments.last() {
                if prev.end() != base {
                    return Err(BrokerError::Corrupt {
                        segment: base,
                        position: 0,
                    });
                }
            }
            let path = dir.join(segment_name(base));
            let (positions, valid_len, damaged) = scan(&path)?;
            let is_last = i + 1 == count;
            if damaged {
                if !is_last {
                    return Err(BrokerError::Corrupt {
                        segment: base,
                        position: valid_len,
                    });
                }
                let f = OpenOptions::new().write(true).open(&path)?;
                f.set_len(valid_len)?;
                f.sync_all()?;
            }
            segments.push(Segment {
                base,
                path,
                positions,
                len: valid_len,
            });
        }

        let active = match segments.last() {
            Some(s) => Some(OpenOptions::new().append(true).open(&s.path)?),
            None => None,
        };
        let mut log = Log {
            dir: dir.to_path_buf(),
            cfg,
            segments,
            active,
            unsynced: 0,
        };
        log.apply_retention()?;
        Ok(log)
    }

    /// Offset the next append will receive (one past the last record).
    pub fn next_offset(&self) -> u64 {
        self.segments.last().map_or(0, Segment::end)
    }

    /// Offset of the oldest record still on disk.
    pub fn earliest_offset(&self) -> u64 {
        self.segments.first().map_or(0, |s| s.base)
    }

    /// Append a payload, then sync according to the fsync policy. Returns its offset.
    pub fn append(&mut self, payload: &[u8]) -> Result<u64, BrokerError> {
        let offset = self.append_unsynced(payload)?;
        match self.cfg.fsync {
            FsyncPolicy::Always => self.flush()?,
            FsyncPolicy::EveryN(n) if self.unsynced >= n.max(1) => self.flush()?,
            _ => {}
        }
        Ok(offset)
    }

    /// Append a payload without syncing. Returns its offset. The record is not durable until a
    /// sync covers it: see [`Log::sync_handle`].
    pub fn append_unsynced(&mut self, payload: &[u8]) -> Result<u64, BrokerError> {
        if payload.len() > MAX_RECORD_LEN {
            return Err(BrokerError::TooLarge(payload.len()));
        }
        let rec_len = HEADER_LEN + payload.len() as u64;
        let need_roll = match self.segments.last() {
            None => true,
            Some(s) => s.len > 0 && s.len + rec_len > self.cfg.segment_max_bytes,
        };
        if need_roll {
            self.roll()?;
        }

        let offset = self.next_offset();
        let len_bytes = (payload.len() as u32).to_le_bytes();
        let crc = record_crc(&len_bytes, payload);
        let mut buf = Vec::with_capacity(rec_len as usize);
        buf.extend_from_slice(&len_bytes);
        buf.extend_from_slice(&crc.to_le_bytes());
        buf.extend_from_slice(payload);

        let file = self.active.as_mut().ok_or(BrokerError::Corrupt {
            segment: 0,
            position: 0,
        })?;
        file.write_all(&buf)?;
        let seg = self.segments.last_mut().ok_or(BrokerError::Corrupt {
            segment: 0,
            position: 0,
        })?;
        seg.positions.push(seg.len);
        seg.len += rec_len;

        self.unsynced += 1;
        Ok(offset)
    }

    /// A second handle to the active segment, so a caller can sync it without holding the log's
    /// lock. Records written before the handle was taken are covered by a sync of that handle.
    /// `None` if the log has no segment yet.
    pub fn sync_handle(&self) -> Result<Option<File>, BrokerError> {
        match self.active.as_ref() {
            Some(f) => Ok(Some(f.try_clone()?)),
            None => Ok(None),
        }
    }

    /// Force buffered data to disk.
    pub fn flush(&mut self) -> Result<(), BrokerError> {
        if let Some(f) = self.active.as_mut() {
            f.sync_data()?;
        }
        self.unsynced = 0;
        Ok(())
    }

    fn roll(&mut self) -> Result<(), BrokerError> {
        if let Some(f) = self.active.take() {
            f.sync_data()?;
        }
        let base = self.next_offset();
        let path = self.dir.join(segment_name(base));
        let file = OpenOptions::new()
            .create_new(true)
            .append(true)
            .open(&path)?;
        self.segments.push(Segment {
            base,
            path,
            positions: Vec::new(),
            len: 0,
        });
        self.active = Some(file);
        self.unsynced = 0;
        self.apply_retention()
    }

    fn apply_retention(&mut self) -> Result<(), BrokerError> {
        if let Retention::MaxSegments(max) = self.cfg.retention {
            let max = max.max(1);
            while self.segments.len() > max {
                let old = self.segments.remove(0);
                fs::remove_file(&old.path)?;
            }
        }
        Ok(())
    }

    /// Read up to `max` records starting at `from`. Reading before [`Log::earliest_offset`]
    /// returns [`BrokerError::Expired`].
    pub fn read(&self, from: u64, max: usize) -> Result<Vec<Record>, BrokerError> {
        let earliest = self.earliest_offset();
        let end = self.next_offset();
        if from < earliest {
            return Err(BrokerError::Expired { earliest });
        }
        let mut out = Vec::new();
        if from >= end || max == 0 {
            return Ok(out);
        }
        let mut seg_idx = self.segments.partition_point(|s| s.end() <= from);
        let mut open: Option<(usize, File)> = None;
        let mut off = from;
        while out.len() < max && off < end {
            let seg = &self.segments[seg_idx];
            if off >= seg.end() {
                seg_idx += 1;
                continue;
            }
            if open.as_ref().map(|(i, _)| *i) != Some(seg_idx) {
                open = Some((seg_idx, File::open(&seg.path)?));
            }
            let pos = seg.positions[(off - seg.base) as usize];
            let file = open.as_mut().map(|(_, f)| f).ok_or(BrokerError::Corrupt {
                segment: seg.base,
                position: pos,
            })?;
            let payload = read_record(file, pos, seg.base)?;
            out.push(Record {
                offset: off,
                payload,
            });
            off += 1;
        }
        Ok(out)
    }

    /// Store a consumer's committed offset (write to a temp file, then rename).
    pub fn commit(&self, consumer: &str, offset: u64) -> Result<(), BrokerError> {
        validate_consumer(consumer)?;
        let dir = self.dir.join("consumers");
        fs::create_dir_all(&dir)?;
        let tmp = dir.join(std::format!("{consumer}.tmp"));
        {
            let mut f = File::create(&tmp)?;
            f.write_all(std::format!("{offset}\n").as_bytes())?;
            f.sync_all()?;
        }
        fs::rename(&tmp, dir.join(consumer))?;
        Ok(())
    }

    /// Committed offset for `consumer`, if any.
    pub fn committed(&self, consumer: &str) -> Result<Option<u64>, BrokerError> {
        validate_consumer(consumer)?;
        let path = self.dir.join("consumers").join(consumer);
        match fs::read_to_string(&path) {
            Ok(text) => text
                .trim()
                .parse::<u64>()
                .map(Some)
                .map_err(|_| BrokerError::Corrupt {
                    segment: 0,
                    position: 0,
                }),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e.into()),
        }
    }
}

fn read_record(file: &mut File, pos: u64, segment: u64) -> Result<Vec<u8>, BrokerError> {
    file.seek(SeekFrom::Start(pos))?;
    let mut header = [0u8; 8];
    if read_full(file, &mut header)? < header.len() {
        return Err(BrokerError::Corrupt {
            segment,
            position: pos,
        });
    }
    let len_bytes = [header[0], header[1], header[2], header[3]];
    let len = u32::from_le_bytes(len_bytes) as usize;
    let crc = u32::from_le_bytes([header[4], header[5], header[6], header[7]]);
    if len > MAX_RECORD_LEN {
        return Err(BrokerError::Corrupt {
            segment,
            position: pos,
        });
    }
    let mut payload = vec![0u8; len];
    if read_full(file, &mut payload)? < len || record_crc(&len_bytes, &payload) != crc {
        return Err(BrokerError::Corrupt {
            segment,
            position: pos,
        });
    }
    Ok(payload)
}

/// Consumer names: 1 to 64 characters from `[A-Za-z0-9_-]`.
pub fn validate_consumer(name: &str) -> Result<(), BrokerError> {
    let ok = !name.is_empty()
        && name.len() <= 64
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    if ok {
        Ok(())
    } else {
        Err(BrokerError::InvalidName(name.to_string()))
    }
}
