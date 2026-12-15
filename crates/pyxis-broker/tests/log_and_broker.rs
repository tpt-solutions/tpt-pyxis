// Copyright (c) 2026 TPT Solutions
// SPDX-License-Identifier: MIT OR Apache-2.0
//! Log durability, crash recovery, retention, replay, and fan-out.

use pyxis_broker::broker::Broker;
use pyxis_broker::log::{FsyncPolicy, Log, LogConfig, Retention};
use pyxis_broker::BrokerError;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

static COUNTER: AtomicU64 = AtomicU64::new(0);

/// A fresh directory under the system temp dir, removed on drop.
struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(std::format!(
            "pyxis-{tag}-{}-{n}-{nanos}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).unwrap();
        TempDir(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn small_segments() -> LogConfig {
    LogConfig {
        segment_max_bytes: 64,
        fsync: FsyncPolicy::Always,
        retention: Retention::KeepAll,
    }
}

fn segment_files(dir: &std::path::Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "seg"))
        .collect();
    v.sort();
    v
}

#[test]
fn append_read_and_reopen_preserves_records() {
    let tmp = TempDir::new("reopen");
    {
        let mut log = Log::open(&tmp.0, small_segments()).unwrap();
        for i in 0..20u8 {
            assert_eq!(log.append(&[i; 10]).unwrap(), i as u64);
        }
        assert!(segment_files(&tmp.0).len() > 1, "expected several segments");
    }
    let log = Log::open(&tmp.0, small_segments()).unwrap();
    assert_eq!(log.next_offset(), 20);
    let recs = log.read(5, 100).unwrap();
    assert_eq!(recs.len(), 15);
    for (k, r) in recs.iter().enumerate() {
        assert_eq!(r.offset, 5 + k as u64);
        assert_eq!(r.payload, vec![(5 + k) as u8; 10]);
    }
}

#[test]
fn truncated_tail_is_recovered_by_cutting_the_torn_record() {
    let tmp = TempDir::new("torn");
    let cfg = LogConfig::default();
    {
        let mut log = Log::open(&tmp.0, cfg).unwrap();
        log.append(b"first").unwrap();
        log.append(b"second").unwrap();
        log.append(b"third-record-that-gets-torn").unwrap();
    }
    let seg = segment_files(&tmp.0).pop().unwrap();
    let full = fs::metadata(&seg).unwrap().len();
    // Cut the last record in half: a crash during write.
    let f = OpenOptions::new().write(true).open(&seg).unwrap();
    f.set_len(full - 10).unwrap();
    drop(f);

    let mut log = Log::open(&tmp.0, cfg).unwrap();
    assert_eq!(log.next_offset(), 2);
    let recs = log.read(0, 10).unwrap();
    assert_eq!(
        recs.iter().map(|r| r.payload.clone()).collect::<Vec<_>>(),
        vec![b"first".to_vec(), b"second".to_vec()]
    );
    // The log keeps working after recovery.
    assert_eq!(log.append(b"after-crash").unwrap(), 2);
    drop(log);
    let log = Log::open(&tmp.0, cfg).unwrap();
    assert_eq!(log.read(2, 1).unwrap()[0].payload, b"after-crash");
}

#[test]
fn crc_mismatch_at_tail_is_treated_as_torn() {
    let tmp = TempDir::new("crc");
    let cfg = LogConfig::default();
    {
        let mut log = Log::open(&tmp.0, cfg).unwrap();
        log.append(b"good").unwrap();
        log.append(b"bad!").unwrap();
    }
    let seg = segment_files(&tmp.0).pop().unwrap();
    let mut bytes = fs::read(&seg).unwrap();
    let last = bytes.len() - 1;
    bytes[last] ^= 0xFF; // flip a payload byte of the second record
    fs::write(&seg, &bytes).unwrap();

    let log = Log::open(&tmp.0, cfg).unwrap();
    assert_eq!(log.next_offset(), 1);
    assert_eq!(log.read(0, 5).unwrap()[0].payload, b"good");
}

#[test]
fn damage_in_an_earlier_segment_is_an_error() {
    let tmp = TempDir::new("midcorrupt");
    {
        let mut log = Log::open(&tmp.0, small_segments()).unwrap();
        for _ in 0..10 {
            log.append(&[7u8; 20]).unwrap();
        }
    }
    let first = segment_files(&tmp.0)[0].clone();
    let mut f = OpenOptions::new().write(true).open(&first).unwrap();
    f.write_all(&[0xAB, 0xCD]).unwrap(); // overwrite the first record's header
    drop(f);
    assert!(matches!(
        Log::open(&tmp.0, small_segments()),
        Err(BrokerError::Corrupt { .. })
    ));
}

#[test]
fn retention_drops_old_segments_and_reports_expiry() {
    let tmp = TempDir::new("retain");
    let cfg = LogConfig {
        segment_max_bytes: 64,
        fsync: FsyncPolicy::Never,
        retention: Retention::MaxSegments(2),
    };
    let mut log = Log::open(&tmp.0, cfg).unwrap();
    for i in 0..30u8 {
        log.append(&[i; 20]).unwrap();
    }
    assert!(segment_files(&tmp.0).len() <= 2);
    let earliest = log.earliest_offset();
    assert!(earliest > 0);
    match log.read(0, 1) {
        Err(BrokerError::Expired { earliest: e }) => assert_eq!(e, earliest),
        other => panic!("expected Expired, got {other:?}"),
    }
    assert_eq!(
        log.read(earliest, 1).unwrap()[0].payload,
        vec![earliest as u8; 20]
    );
}

#[test]
fn consumer_offsets_persist_and_validate_names() {
    let tmp = TempDir::new("offsets");
    let log = Log::open(&tmp.0, LogConfig::default()).unwrap();
    assert_eq!(log.committed("ingest-1").unwrap(), None);
    log.commit("ingest-1", 41).unwrap();
    log.commit("ingest-1", 42).unwrap();
    assert_eq!(log.committed("ingest-1").unwrap(), Some(42));
    assert!(matches!(
        log.commit("../escape", 1),
        Err(BrokerError::InvalidName(_))
    ));
}

#[test]
fn oversized_payload_is_rejected() {
    let tmp = TempDir::new("big");
    let mut log = Log::open(&tmp.0, LogConfig::default()).unwrap();
    let big = vec![0u8; pyxis_broker::log::MAX_RECORD_LEN + 1];
    assert!(matches!(log.append(&big), Err(BrokerError::TooLarge(_))));
}

#[test]
fn broker_subscription_replays_backlog_then_streams_live() {
    let tmp = TempDir::new("fanout");
    let broker = Broker::open(&tmp.0, LogConfig::default()).unwrap();
    for i in 0..5u8 {
        broker.publish("telemetry.validated", &[i]).unwrap();
    }
    let mut sub = broker.subscribe("telemetry.validated", 2, 16).unwrap();
    assert_eq!(sub.recv().unwrap().payload.as_ref(), &[2]);
    assert_eq!(sub.recv().unwrap().payload.as_ref(), &[3]);
    assert_eq!(sub.recv().unwrap().payload.as_ref(), &[4]);

    // Live messages arrive after catch-up, with no gap or duplicate.
    let writer = std::thread::scope(|s| {
        let h = s.spawn(|| {
            for i in 5..50u8 {
                broker.publish("telemetry.validated", &[i]).unwrap();
            }
        });
        let mut got = Vec::new();
        for _ in 5..50u8 {
            got.push(sub.recv().unwrap().payload[0]);
        }
        h.join().unwrap();
        got
    });
    assert_eq!(writer, (5..50u8).collect::<Vec<_>>());
    assert_eq!(broker.end_offset("telemetry.validated").unwrap(), 50);
}

#[test]
fn slow_subscriber_applies_backpressure_without_loss() {
    let tmp = TempDir::new("backpressure");
    let broker = std::sync::Arc::new(Broker::open(&tmp.0, LogConfig::default()).unwrap());
    let mut sub = broker.subscribe("t", 0, 2).unwrap();
    let b2 = std::sync::Arc::clone(&broker);
    let producer = std::thread::spawn(move || {
        for i in 0..200u32 {
            b2.publish("t", &i.to_be_bytes()).unwrap();
        }
    });
    // Consume slowly; the producer must wait rather than drop messages.
    for i in 0..200u32 {
        if i % 50 == 0 {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let m = sub.recv().unwrap();
        assert_eq!(m.payload.as_ref(), &i.to_be_bytes());
    }
    producer.join().unwrap();
}

#[test]
fn invalid_topic_is_rejected() {
    let tmp = TempDir::new("topic");
    let broker = Broker::open(&tmp.0, LogConfig::default()).unwrap();
    assert!(matches!(
        broker.publish("Bad/Topic", b"x"),
        Err(BrokerError::InvalidName(_))
    ));
}
