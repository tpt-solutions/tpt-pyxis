// Copyright (c) 2026 TPT Solutions
// SPDX-License-Identifier: MIT OR Apache-2.0
//! Randomised robustness tests for the byte-level parsers: random input and
//! mutations of valid input must never panic. This is property testing, not
//! coverage-guided fuzzing. cargo-fuzz needs nightly and is a Phase 1 follow-up.

use pyxis_core::nmea;
use pyxis_core::ubx;
use pyxis_core::utp::{self, DeviceType, Kinematics, Position, Utp, Validation, MAX_INPUT_LEN};
use pyxis_testkit::Rng;

const CASES: usize = 20_000;

fn random_bytes(r: &mut Rng, max: usize) -> Vec<u8> {
    let n = r.range_i64(0, max as i64) as usize;
    (0..n).map(|_| r.next_u64() as u8).collect()
}

/// Random ASCII-ish text, biased towards NMEA and JSON punctuation.
fn random_text(r: &mut Rng, max: usize) -> String {
    const ALPHA: &[u8] = b"$*,.:-+0123456789ABCDEFGHNMSEWRTVQLIOP{}[]\"\\ :truefalsenul\t\r\n";
    let n = r.range_i64(0, max as i64) as usize;
    (0..n)
        .map(|_| ALPHA[r.range_i64(0, ALPHA.len() as i64 - 1) as usize] as char)
        .collect()
}

fn valid_utp() -> String {
    let u = Utp {
        device_id: "dev-fuzz-1",
        device_type: DeviceType::MobileIos,
        timestamp_utc: 1_702_648_200_123,
        position: Position {
            lat: -36.8485,
            lon: 174.7633,
            alt_m: 12.4,
            hdop: 1.2,
        },
        kinematics: Kinematics {
            speed_ms: 14.5,
            heading_deg: 270.1,
            accel_ms2: 0.8,
        },
        validation: Validation {
            qf_lra_passed: true,
            spoofing_risk_score: 0.02,
        },
        signature: &"ab".repeat(64),
    };
    let mut buf = [0u8; MAX_INPUT_LEN];
    let n = utp::encode(&u, true, &mut buf).unwrap();
    String::from_utf8(buf[..n].to_vec()).unwrap()
}

#[test]
fn nmea_never_panics_on_noise_or_mutation() {
    let seeds = [
        "$GPGGA,123519,4807.038,N,01131.000,E,1,08,0.9,545.4,M,46.9,M,,*47",
        "$GPRMC,123519,A,4807.038,N,01131.000,E,022.4,084.4,230394,003.1,W*6A",
    ];
    let mut r = Rng::new(0x4E4D_4541);
    for i in 0..CASES {
        let input = if i % 2 == 0 {
            random_text(&mut r, 120)
        } else {
            let mut b = seeds[i % seeds.len()].as_bytes().to_vec();
            for _ in 0..r.range_i64(1, 4) {
                let at = r.range_i64(0, b.len() as i64 - 1) as usize;
                b[at] = r.next_u64() as u8;
            }
            String::from_utf8_lossy(&b).into_owned()
        };
        let _ = nmea::parse(&input);
    }
}

#[test]
fn ubx_never_panics_on_noise() {
    let mut r = Rng::new(0x0B10_0000);
    for _ in 0..CASES {
        let mut bytes = random_bytes(&mut r, 1100);
        if bytes.len() >= 2 && r.next_u64() % 2 == 0 {
            bytes[0] = ubx::SYNC1;
            bytes[1] = ubx::SYNC2;
        }
        if let Ok((frame, used)) = ubx::parse_frame(&bytes) {
            assert!(used <= bytes.len());
            assert!(frame.payload.len() <= ubx::MAX_PAYLOAD);
        }
    }
}

#[test]
fn utp_decoder_never_panics_and_accepted_input_is_canonical() {
    let mut r = Rng::new(0x0055_4D50);
    let base = valid_utp();
    for i in 0..CASES {
        let input = if i % 3 == 0 {
            random_text(&mut r, 300)
        } else {
            let mut b = base.clone().into_bytes();
            for _ in 0..r.range_i64(1, 6) {
                let at = r.range_i64(0, b.len() as i64 - 1) as usize;
                b[at] = r.next_u64() as u8;
            }
            String::from_utf8_lossy(&b).into_owned()
        };
        if let Ok(decoded) = utp::decode(&input) {
            // Anything the decoder accepts must re-encode without error.
            let mut out = [0u8; MAX_INPUT_LEN];
            let n = utp::encode(&decoded, true, &mut out).expect("accepted input must re-encode");
            // And the canonical re-encoding must decode to the same value.
            let again = utp::decode(core::str::from_utf8(&out[..n]).unwrap()).unwrap();
            assert_eq!(again, decoded);
        }
    }
}
