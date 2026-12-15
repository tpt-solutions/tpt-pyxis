// Copyright (c) 2026 TPT Solutions
// SPDX-License-Identifier: MIT OR Apache-2.0
//! After a restart, the pipeline must still reject duplicates and motion that
//! the previous run would have rejected. Both are restored from the broker log.

use pyxis_broker::broker::Broker;
use pyxis_broker::log::LogConfig;
use pyxis_core::qf_lra::DEFAULT_LIMITS;
use pyxis_core::sign::{hex_encode, public_key, sign, SIGNATURE_LEN};
use pyxis_core::utp::{self, DeviceType, Kinematics, Position, Utp, Validation, MAX_INPUT_LEN};
use pyxis_ingest::pipeline::{Pipeline, Reject, Verdict};
use pyxis_ingest::registry::Registry;
use std::sync::Arc;

const SECRET: [u8; 32] = [21; 32];
const DEV: &str = "dev-restart";

fn signed(ts: i64, lon: f64) -> String {
    let base = Utp {
        device_id: DEV,
        device_type: DeviceType::Esp32Tracker,
        timestamp_utc: ts,
        position: Position {
            lat: -36.85,
            lon,
            alt_m: 5.0,
            hdop: 1.0,
        },
        kinematics: Kinematics {
            speed_ms: 0.0,
            heading_deg: 0.0,
            accel_ms2: 0.0,
        },
        validation: Validation {
            qf_lra_passed: true,
            spoofing_risk_score: 0.0,
        },
        signature: "",
    };
    let mut buf = [0u8; MAX_INPUT_LEN];
    let n = utp::encode(&base, false, &mut buf).unwrap();
    let sig: [u8; SIGNATURE_LEN] = sign(&SECRET, &buf[..n]);
    let mut hex = [0u8; 128];
    hex_encode(&sig, &mut hex).unwrap();
    let signed = Utp {
        signature: std::str::from_utf8(&hex).unwrap(),
        ..base
    };
    let n = utp::encode(&signed, true, &mut buf).unwrap();
    String::from_utf8(buf[..n].to_vec()).unwrap()
}

fn registry() -> Registry {
    let hex: String = public_key(&SECRET)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    Registry::parse(&format!("{DEV} {hex}")).unwrap()
}

#[test]
fn restart_keeps_dedup_and_motion_checks() {
    let dir = std::env::temp_dir().join(format!("pyxis-recovery-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let first = signed(1_000, 174.7633);
    {
        let broker = Arc::new(Broker::open(&dir, LogConfig::default()).unwrap());
        let p = Pipeline::new(registry(), DEFAULT_LIMITS, Arc::clone(&broker), 100);
        assert!(matches!(p.process(&first), Verdict::Accepted { .. }));
    }

    // Restart: new broker handle, new pipeline, state rebuilt from the log.
    let broker = Arc::new(Broker::open(&dir, LogConfig::default()).unwrap());
    let p = Pipeline::new(registry(), DEFAULT_LIMITS, Arc::clone(&broker), 100);
    assert_eq!(p.recover_from(&broker).unwrap(), 1);

    assert_eq!(p.process(&first), Verdict::Rejected(Reject::Duplicate));
    // Five kilometres east one second later: rejected only if the last sample was restored.
    let teleport = signed(2_000, 174.8100);
    assert_eq!(
        p.process(&teleport),
        Verdict::Rejected(Reject::Qf(pyxis_core::qf_lra::Reason::ImpliedSpeed))
    );
    // A plausible follow-on sample is still accepted.
    let next = signed(2_000, 174.7633);
    assert!(matches!(p.process(&next), Verdict::Accepted { .. }));

    let _ = std::fs::remove_dir_all(dir);
}
