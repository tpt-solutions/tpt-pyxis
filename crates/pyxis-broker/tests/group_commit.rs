// Copyright (c) 2026 TPT Solutions
// SPDX-License-Identifier: MIT OR Apache-2.0
//! Concurrent publishers with group commit: offsets are contiguous, a live subscriber sees every
//! record once and in order, and everything acknowledged survives a reopen.

use pyxis_broker::broker::Broker;
use pyxis_broker::log::LogConfig;
use std::path::PathBuf;
use std::sync::Arc;

const PUBLISHERS: usize = 8;
const PER_PUBLISHER: usize = 50;
const TOTAL: usize = PUBLISHERS * PER_PUBLISHER;

fn dir(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(std::format!("pyxis-gc-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    d
}

fn run_publishers(broker: &Arc<Broker>) -> Vec<u64> {
    let handles: Vec<_> = (0..PUBLISHERS)
        .map(|p| {
            let b = Arc::clone(broker);
            std::thread::spawn(move || {
                (0..PER_PUBLISHER)
                    .map(|i| {
                        let payload = std::format!("p{p}-{i}");
                        b.publish("telemetry.validated", payload.as_bytes())
                            .unwrap()
                    })
                    .collect::<Vec<u64>>()
            })
        })
        .collect();
    let mut offsets: Vec<u64> = handles
        .into_iter()
        .flat_map(|h| h.join().unwrap())
        .collect();
    offsets.sort_unstable();
    offsets
}

#[test]
fn concurrent_publishes_get_contiguous_offsets() {
    let d = dir("offsets");
    let broker = Arc::new(Broker::open(&d, LogConfig::default()).unwrap());
    let offsets = run_publishers(&broker);
    assert_eq!(offsets, (0..TOTAL as u64).collect::<Vec<_>>());
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn live_subscriber_sees_every_record_once_in_order() {
    let d = dir("live");
    let broker = Arc::new(Broker::open(&d, LogConfig::default()).unwrap());
    let mut sub = broker
        .subscribe("telemetry.validated", 0, TOTAL + 16)
        .unwrap();
    let publisher = {
        let b = Arc::clone(&broker);
        std::thread::spawn(move || run_publishers(&b))
    };
    let mut seen = Vec::with_capacity(TOTAL);
    for _ in 0..TOTAL {
        seen.push(sub.recv().unwrap().offset);
    }
    let offsets = publisher.join().unwrap();
    assert_eq!(offsets.len(), TOTAL);
    assert_eq!(seen, (0..TOTAL as u64).collect::<Vec<_>>());
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn acknowledged_records_survive_reopen() {
    let d = dir("reopen");
    {
        let broker = Arc::new(Broker::open(&d, LogConfig::default()).unwrap());
        run_publishers(&broker);
    }
    let broker = Broker::open(&d, LogConfig::default()).unwrap();
    assert_eq!(
        broker.end_offset("telemetry.validated").unwrap(),
        TOTAL as u64
    );
    let mut next = 0u64;
    let mut count = 0usize;
    while next < TOTAL as u64 {
        let batch = broker.read("telemetry.validated", next, 64).unwrap();
        assert!(!batch.is_empty(), "stopped at {next}");
        for m in &batch {
            assert_eq!(m.offset, next);
            next += 1;
            count += 1;
        }
    }
    assert_eq!(count, TOTAL);
    let _ = std::fs::remove_dir_all(d);
}
