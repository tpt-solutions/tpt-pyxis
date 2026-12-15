// Copyright (c) 2026 TPT Solutions
// SPDX-License-Identifier: MIT OR Apache-2.0
//! Zero-dependency compression for offline buffers (todo Phase 1).
//!
//! A greedy LZ77 with a 64 KiB window, using a hash of four bytes to find matches.
//!
//! **Container.** `magic "PZ1" | original length u32 LE | CRC-32 of original u32 LE | body`.
//!
//! **Body.** A sequence of ops:
//! * `0x00..=0x7F`: literal run of `op + 1` bytes (1 to 128), followed by those bytes.
//! * `0x80..=0xFF`: match of `(op & 0x7F) + 4` bytes (4 to 131), followed by a
//!   2-byte LE distance (1 to 65535) back into the output.
//!
//! The decoder checks every distance, length and total against the header and a
//! caller-supplied output limit, so a hostile buffer cannot expand without bound.

#![forbid(unsafe_code)]

use std::fmt;

const MAGIC: &[u8; 3] = b"PZ1";
const HEADER_LEN: usize = 3 + 4 + 4;
const WINDOW: usize = 65_535;
const MIN_MATCH: usize = 4;
const MAX_MATCH: usize = 131;
const MAX_LITERAL: usize = 128;
const HASH_BITS: u32 = 15;

/// Decode error.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    /// The header magic is wrong.
    BadMagic,
    /// The input ends before the declared data.
    Truncated,
    /// A match points before the start of the output, or has distance zero.
    BadDistance,
    /// The declared or decoded size exceeds the caller's limit.
    OutputTooLarge,
    /// Decoded length differs from the header.
    LengthMismatch,
    /// CRC-32 of the decoded data differs from the header.
    ChecksumMismatch,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let s = match self {
            Error::BadMagic => "bad magic",
            Error::Truncated => "truncated input",
            Error::BadDistance => "match distance out of range",
            Error::OutputTooLarge => "output exceeds limit",
            Error::LengthMismatch => "decoded length does not match header",
            Error::ChecksumMismatch => "checksum mismatch",
        };
        f.write_str(s)
    }
}

impl std::error::Error for Error {}

fn crc32(data: &[u8]) -> u32 {
    let mut c = 0xFFFF_FFFFu32;
    for &b in data {
        c ^= b as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 {
                0xEDB8_8320 ^ (c >> 1)
            } else {
                c >> 1
            };
        }
    }
    !c
}

fn hash4(b: &[u8]) -> usize {
    let v = u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
    (v.wrapping_mul(0x9E37_79B1) >> (32 - HASH_BITS)) as usize
}

fn flush_literals(out: &mut Vec<u8>, lits: &[u8]) {
    for chunk in lits.chunks(MAX_LITERAL) {
        out.push((chunk.len() - 1) as u8);
        out.extend_from_slice(chunk);
    }
}

/// Compress `input`. Always succeeds. Incompressible data grows by a small bounded amount.
pub fn compress(input: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(HEADER_LEN + input.len() / 2 + 16);
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&(input.len() as u32).to_le_bytes());
    out.extend_from_slice(&crc32(input).to_le_bytes());

    let mut table = vec![usize::MAX; 1 << HASH_BITS];
    let mut lits_start = 0usize;
    let mut i = 0usize;
    while i + MIN_MATCH <= input.len() {
        let h = hash4(&input[i..]);
        let cand = table[h];
        table[h] = i;
        let mut matched = 0usize;
        if cand != usize::MAX
            && i - cand <= WINDOW
            && input[cand..cand + MIN_MATCH] == input[i..i + MIN_MATCH]
        {
            let max = (input.len() - i).min(MAX_MATCH);
            matched = MIN_MATCH;
            while matched < max && input[cand + matched] == input[i + matched] {
                matched += 1;
            }
        }
        if matched >= MIN_MATCH {
            flush_literals(&mut out, &input[lits_start..i]);
            let dist = (i - cand) as u16;
            out.push(0x80 | (matched - MIN_MATCH) as u8);
            out.extend_from_slice(&dist.to_le_bytes());
            // Index the positions inside the match so later data can refer back to them.
            for j in (i + 1)..(i + matched).min(input.len().saturating_sub(MIN_MATCH - 1)) {
                table[hash4(&input[j..])] = j;
            }
            i += matched;
            lits_start = i;
        } else {
            i += 1;
        }
    }
    flush_literals(&mut out, &input[lits_start..]);
    out
}

/// Decompress a buffer produced by [`compress`]. `max_output` bounds the decoded size.
pub fn decompress(data: &[u8], max_output: usize) -> Result<Vec<u8>, Error> {
    if data.len() < HEADER_LEN {
        return Err(Error::Truncated);
    }
    if &data[..3] != MAGIC {
        return Err(Error::BadMagic);
    }
    let len = u32::from_le_bytes([data[3], data[4], data[5], data[6]]) as usize;
    let crc = u32::from_le_bytes([data[7], data[8], data[9], data[10]]);
    if len > max_output {
        return Err(Error::OutputTooLarge);
    }
    let body = &data[HEADER_LEN..];
    let mut out = Vec::with_capacity(len);
    let mut p = 0usize;
    while p < body.len() {
        let op = body[p];
        p += 1;
        if op < 0x80 {
            let n = op as usize + 1;
            let lit = body.get(p..p + n).ok_or(Error::Truncated)?;
            if out.len() + n > len {
                return Err(Error::LengthMismatch);
            }
            out.extend_from_slice(lit);
            p += n;
        } else {
            let n = (op & 0x7F) as usize + MIN_MATCH;
            let d = body.get(p..p + 2).ok_or(Error::Truncated)?;
            let dist = u16::from_le_bytes([d[0], d[1]]) as usize;
            p += 2;
            if dist == 0 || dist > out.len() {
                return Err(Error::BadDistance);
            }
            if out.len() + n > len {
                return Err(Error::LengthMismatch);
            }
            let start = out.len() - dist;
            for k in 0..n {
                let b = out[start + k];
                out.push(b);
            }
        }
    }
    if out.len() != len {
        return Err(Error::LengthMismatch);
    }
    if crc32(&out) != crc {
        return Err(Error::ChecksumMismatch);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_small_and_empty_inputs() {
        for input in [&b""[..], b"a", b"abc", b"abcd", b"abcdabcdabcd"] {
            let c = compress(input);
            assert_eq!(decompress(&c, 1 << 20).unwrap(), input);
        }
    }

    #[test]
    fn repetitive_telemetry_shrinks_substantially() {
        let line =
            b"{\"device_id\":\"dev-1\",\"device_type\":\"mobile_ios\",\"lat\":-36.8485000}\n";
        let input: Vec<u8> = line
            .iter()
            .cycle()
            .take(line.len() * 200)
            .copied()
            .collect();
        let c = compress(&input);
        assert!(c.len() * 5 < input.len(), "{} -> {}", input.len(), c.len());
        assert_eq!(decompress(&c, input.len()).unwrap(), input);
    }

    #[test]
    fn long_runs_use_matches_across_the_literal_limit() {
        let input = vec![7u8; 100_000];
        let c = compress(&input);
        // Format ceiling: a 131-byte match costs 3 bytes, so the best ratio is about 43:1.
        assert!(c.len() < 2_400, "{}", c.len());
        assert_eq!(decompress(&c, input.len()).unwrap(), input);
    }

    #[test]
    fn random_data_round_trips_with_bounded_growth() {
        let mut r = pyxis_testkit::Rng::new(77);
        let input: Vec<u8> = (0..50_000).map(|_| r.next_u64() as u8).collect();
        let c = compress(&input);
        assert!(c.len() < input.len() + input.len() / 100 + 16);
        assert_eq!(decompress(&c, input.len()).unwrap(), input);
    }

    #[test]
    fn rejects_corruption_and_limits() {
        let input = b"the quick brown fox jumps over the lazy dog, the quick brown fox".to_vec();
        let c = compress(&input);
        assert_eq!(decompress(&c, input.len() - 1), Err(Error::OutputTooLarge));
        let mut bad_magic = c.clone();
        bad_magic[0] = b'X';
        assert_eq!(decompress(&bad_magic, 1 << 20), Err(Error::BadMagic));
        assert!(decompress(&c[..c.len() - 1], 1 << 20).is_err());
        let mut bad_crc = c.clone();
        bad_crc[7] ^= 1;
        assert_eq!(decompress(&bad_crc, 1 << 20), Err(Error::ChecksumMismatch));
        let mut bad_body = c.clone();
        let last = bad_body.len() - 1;
        bad_body[last] ^= 0x40;
        assert!(decompress(&bad_body, 1 << 20).is_err());
    }

    #[test]
    fn match_before_start_is_rejected() {
        // Header for 4 bytes, then a match op with distance 5 and no prior output.
        let mut buf = Vec::new();
        buf.extend_from_slice(MAGIC);
        buf.extend_from_slice(&4u32.to_le_bytes());
        buf.extend_from_slice(&0u32.to_le_bytes());
        buf.extend_from_slice(&[0x80, 5, 0]);
        assert_eq!(decompress(&buf, 1 << 20), Err(Error::BadDistance));
    }
}
