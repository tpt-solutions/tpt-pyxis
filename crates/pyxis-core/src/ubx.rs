// Copyright (c) 2026 TPT Solutions
// SPDX-License-Identifier: MIT OR Apache-2.0
//! u-blox UBX binary framing (stub).
//!
//! Parses and validates the UBX frame envelope: sync bytes, class, id, length,
//! payload and the Fletcher-8 checksum. Message payloads are not decoded yet.

/// First sync byte.
pub const SYNC1: u8 = 0xB5;
/// Second sync byte.
pub const SYNC2: u8 = 0x62;
/// Largest payload accepted. Larger frames are rejected before any copy.
pub const MAX_PAYLOAD: usize = 1024;

/// A validated UBX frame borrowing its payload from the input buffer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Frame<'a> {
    /// Message class.
    pub class: u8,
    /// Message id within the class.
    pub id: u8,
    /// Payload bytes.
    pub payload: &'a [u8],
}

/// Framing error.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UbxError {
    /// Buffer ends before the frame is complete.
    Incomplete,
    /// Missing or wrong sync bytes at the start of the buffer.
    BadSync,
    /// Declared payload length exceeds [`MAX_PAYLOAD`].
    TooLong,
    /// Fletcher checksum mismatch.
    BadChecksum,
}

/// Fletcher-8 checksum over `bytes` (class, id, length and payload), as used by UBX.
pub fn checksum(bytes: &[u8]) -> (u8, u8) {
    let (mut a, mut b) = (0u8, 0u8);
    for &x in bytes {
        a = a.wrapping_add(x);
        b = b.wrapping_add(a);
    }
    (a, b)
}

/// Parse one frame from the start of `buf`. Returns the frame and the number of bytes consumed.
pub fn parse_frame(buf: &[u8]) -> Result<(Frame<'_>, usize), UbxError> {
    if buf.len() < 2 {
        return Err(UbxError::Incomplete);
    }
    if buf[0] != SYNC1 || buf[1] != SYNC2 {
        return Err(UbxError::BadSync);
    }
    if buf.len() < 6 {
        return Err(UbxError::Incomplete);
    }
    let len = u16::from_le_bytes([buf[4], buf[5]]) as usize;
    if len > MAX_PAYLOAD {
        return Err(UbxError::TooLong);
    }
    let total = 6 + len + 2;
    if buf.len() < total {
        return Err(UbxError::Incomplete);
    }
    let (ck_a, ck_b) = checksum(&buf[2..6 + len]);
    if buf[6 + len] != ck_a || buf[7 + len] != ck_b {
        return Err(UbxError::BadChecksum);
    }
    Ok((
        Frame {
            class: buf[2],
            id: buf[3],
            payload: &buf[6..6 + len],
        },
        total,
    ))
}

/// Encode a frame into `out`. Returns the number of bytes written, or `None` if
/// the payload is too long or `out` is too small.
pub fn encode_frame(class: u8, id: u8, payload: &[u8], out: &mut [u8]) -> Option<usize> {
    if payload.len() > MAX_PAYLOAD {
        return None;
    }
    let total = 8 + payload.len();
    if out.len() < total {
        return None;
    }
    out[0] = SYNC1;
    out[1] = SYNC2;
    out[2] = class;
    out[3] = id;
    out[4..6].copy_from_slice(&(payload.len() as u16).to_le_bytes());
    out[6..6 + payload.len()].copy_from_slice(payload);
    let (a, b) = checksum(&out[2..6 + payload.len()]);
    out[6 + payload.len()] = a;
    out[7 + payload.len()] = b;
    Some(total)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        let mut buf = [0u8; 64];
        let n = encode_frame(0x01, 0x07, &[1, 2, 3, 4], &mut buf).unwrap();
        let (f, used) = parse_frame(&buf[..n]).unwrap();
        assert_eq!(used, n);
        assert_eq!((f.class, f.id), (0x01, 0x07));
        assert_eq!(f.payload, &[1, 2, 3, 4]);
    }

    #[test]
    fn empty_payload_round_trip() {
        let mut buf = [0u8; 8];
        let n = encode_frame(0x0A, 0x04, &[], &mut buf).unwrap();
        assert_eq!(n, 8);
        assert!(parse_frame(&buf).is_ok());
    }

    #[test]
    fn detects_corruption_and_truncation() {
        let mut buf = [0u8; 32];
        let n = encode_frame(0x01, 0x07, &[9, 9, 9], &mut buf).unwrap();
        let mut bad = buf;
        bad[7] ^= 0x01;
        assert_eq!(parse_frame(&bad[..n]), Err(UbxError::BadChecksum));
        assert_eq!(parse_frame(&buf[..n - 1]), Err(UbxError::Incomplete));
        bad[0] = 0x00;
        assert_eq!(parse_frame(&bad[..n]), Err(UbxError::BadSync));
    }

    #[test]
    fn rejects_oversized_declared_length_without_reading_payload() {
        let buf = [SYNC1, SYNC2, 0x01, 0x07, 0xFF, 0xFF];
        assert_eq!(parse_frame(&buf), Err(UbxError::TooLong));
    }

    #[test]
    fn fletcher_known_value() {
        // Checksum of "\x01\x02" by hand: a = 1, 3; b = 1, 4.
        assert_eq!(checksum(&[1, 2]), (3, 4));
    }
}
