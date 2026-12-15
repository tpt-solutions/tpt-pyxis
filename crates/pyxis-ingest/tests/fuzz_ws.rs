// Copyright (c) 2026 TPT Solutions
// SPDX-License-Identifier: MIT OR Apache-2.0
//! Randomised robustness tests for the WebSocket framing and handshake code.

use pyxis_ingest::ws::{self, Limits};
use pyxis_testkit::Rng;
use std::io::Cursor;

#[test]
fn frame_and_message_readers_never_panic() {
    let mut r = Rng::new(0x0057_4253);
    let limits = Limits {
        max_frame: 512,
        max_message: 1024,
    };
    for _ in 0..20_000 {
        let n = r.range_i64(0, 200) as usize;
        let mut bytes: Vec<u8> = (0..n).map(|_| r.next_u64() as u8).collect();
        // Bias the first bytes towards plausible headers so the length paths get exercised.
        if bytes.len() >= 2 && r.next_u64() % 2 == 0 {
            bytes[0] = [0x01, 0x02, 0x81, 0x88, 0x89, 0x8A][r.range_i64(0, 5) as usize];
            bytes[1] = 0x80 | r.range_i64(0, 127) as u8;
        }
        let _ = ws::read_frame(&mut Cursor::new(&bytes), limits.max_frame);
        let _ = ws::read_message(&mut Cursor::new(&bytes), limits);
    }
}

#[test]
fn handshake_reader_never_panics() {
    let mut r = Rng::new(0x0048_5331);
    let valid = "GET /ingest HTTP/1.1\r\nHost: x\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Version: 13\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\r\n";
    for _ in 0..5_000 {
        let mut b = valid.as_bytes().to_vec();
        for _ in 0..r.range_i64(0, 5) {
            let at = r.range_i64(0, b.len() as i64 - 1) as usize;
            b[at] = r.next_u64() as u8;
        }
        let _ = ws::read_handshake(&mut Cursor::new(&b), 4096);
    }
}
