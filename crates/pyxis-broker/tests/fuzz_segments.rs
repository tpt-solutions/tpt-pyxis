// Copyright (c) 2026 TPT Solutions
// SPDX-License-Identifier: MIT OR Apache-2.0
//! Random segment-file contents must never panic the log reader. Opening may fail
//! with an error, and reads must return data or an error.

use pyxis_broker::log::{Log, LogConfig};
use pyxis_testkit::Rng;

#[test]
fn random_segment_contents_never_panic_the_reader() {
    let mut r = Rng::new(0x5345_4731);
    for case in 0..300 {
        let dir =
            std::env::temp_dir().join(std::format!("pyxis-fuzz-seg-{}-{case}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let n = r.range_i64(0, 512) as usize;
        let mut bytes: Vec<u8> = (0..n).map(|_| r.next_u64() as u8).collect();
        // Sometimes start with a plausible header: small length, arbitrary CRC.
        if bytes.len() >= 8 && r.next_u64() % 2 == 0 {
            bytes[0] = r.range_i64(0, 40) as u8;
            bytes[1] = 0;
            bytes[2] = 0;
            bytes[3] = 0;
        }
        std::fs::write(dir.join("00000000000000000000.seg"), &bytes).unwrap();
        if let Ok(log) = Log::open(&dir, LogConfig::default()) {
            let end = log.next_offset();
            let _ = log.read(0, 64);
            let _ = log.read(end.saturating_sub(1), 8);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
