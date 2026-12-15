// Copyright (c) 2026 TPT Solutions
// SPDX-License-Identifier: MIT OR Apache-2.0
//! Random and mutated compressed input must never panic the decoder.

use pyxis_compress::{compress, decompress};
use pyxis_testkit::Rng;

#[test]
fn decoder_never_panics_on_noise_or_mutation() {
    let mut r = Rng::new(0xC0DE_0001);
    let sample = compress(b"abcabcabcabc telemetry telemetry telemetry 12345678 12345678");
    for i in 0..20_000 {
        let mut b: Vec<u8> = if i % 2 == 0 {
            (0..r.range_i64(0, 200))
                .map(|_| r.next_u64() as u8)
                .collect()
        } else {
            sample.clone()
        };
        if i % 2 == 1 {
            for _ in 0..r.range_i64(1, 4) {
                let at = r.range_i64(0, b.len() as i64 - 1) as usize;
                b[at] = r.next_u64() as u8;
            }
        }
        let _ = decompress(&b, 4096);
    }
}

#[test]
fn round_trip_property() {
    // Vec<u8> has no Shrink impl, so this runs as a plain loop. A failure prints the input size.
    let mut r = Rng::new(0xABCD);
    for case in 0..300 {
        let n = r.range_i64(0, 3000) as usize;
        let alphabet = r.range_i64(1, 255) as u64;
        let input: Vec<u8> = (0..n).map(|_| (r.next_u64() % alphabet) as u8).collect();
        let back = decompress(&compress(&input), input.len());
        assert_eq!(
            back.as_deref(),
            Ok(input.as_slice()),
            "case {case}, len {n}"
        );
    }
}
