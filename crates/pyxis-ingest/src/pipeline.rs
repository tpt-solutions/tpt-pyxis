// Copyright (c) 2026 TPT Solutions
// SPDX-License-Identifier: MIT OR Apache-2.0
//! Validation pipeline for one UTP message.
//!
//! Order of checks (first failure wins):
//! 1. size and syntax (`utp::decode`);
//! 2. device is enrolled (registry);
//! 3. Ed25519 signature over the canonical encoding (`verify_strict`);
//! 4. timestamp within the clock-skew window of server time, if one is configured;
//! 5. duplicate `(device_id, timestamp_utc)` within the dedup window;
//! 6. QF_LRA: single-sample bounds and the transition from the device's last accepted sample;
//! 7. publish the original text to `telemetry.validated`.
//!
//! Only accepted messages are published. The payload is published as received,
//! so downstream consumers can re-verify the signature.
//!
//! **Concurrency.** Each device has its own lock, held from the motion check through the
//! publish, so publish order stays consistent per device and devices do not wait for each other.
//! The dedup window has a separate short lock, taken only for set operations. Lock order is device
//! slot, then dedup. The broker groups fsyncs across concurrent publishes (S6).

use crate::metrics::Metrics;
use crate::registry::Registry;
use pyxis_core::qf_lra::{self, Reason, Sample};
use pyxis_core::sign;
use pyxis_core::utp;
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard};

/// Topic on which accepted payloads are published.
pub const TOPIC_VALIDATED: &str = "telemetry.validated";

/// Default clock-skew tolerance used by the binary: five minutes either side of server time (S3/S4).
pub const DEFAULT_MAX_SKEW_MS: i64 = 300_000;

/// Current time in milliseconds since the Unix epoch, for [`Pipeline::with_time_window`].
pub fn system_now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

/// Where accepted payloads go. Implemented for the broker.
pub trait Sink: Send + Sync {
    /// Append `payload` to `topic`. Returns the offset.
    fn publish(&self, topic: &str, payload: &[u8]) -> Result<u64, std::string::String>;
}

impl<T: Sink + ?Sized> Sink for std::sync::Arc<T> {
    fn publish(&self, topic: &str, payload: &[u8]) -> Result<u64, std::string::String> {
        (**self).publish(topic, payload)
    }
}

impl Sink for pyxis_broker::broker::Broker {
    fn publish(&self, topic: &str, payload: &[u8]) -> Result<u64, std::string::String> {
        pyxis_broker::broker::Broker::publish(self, topic, payload).map_err(|e| std::format!("{e}"))
    }
}

/// Why a message was rejected.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reject {
    /// Syntax, size or schema error.
    Malformed,
    /// The device is not in the registry.
    UnknownDevice,
    /// The signature verifies only against a revoked key.
    Revoked,
    /// The signature does not verify against any key.
    BadSignature,
    /// The timestamp is further from server time than the configured window allows.
    ClockSkew,
    /// The same (device, timestamp) was already accepted.
    Duplicate,
    /// A QF_LRA constraint failed.
    Qf(Reason),
    /// The sink failed. Retry is safe.
    Storage,
}

impl Reject {
    /// Stable code sent to the client.
    pub fn code(self) -> &'static str {
        match self {
            Reject::Malformed => "MALFORMED",
            Reject::UnknownDevice => "UNKNOWN_DEVICE",
            Reject::Revoked => "REVOKED",
            Reject::BadSignature => "BAD_SIGNATURE",
            Reject::ClockSkew => "CLOCK_SKEW",
            Reject::Duplicate => "DUPLICATE",
            Reject::Qf(r) => r.as_str(),
            Reject::Storage => "STORAGE",
        }
    }
}

/// Outcome for one message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// Published at this offset.
    Accepted {
        /// Offset in `telemetry.validated`.
        offset: u64,
    },
    /// Not published.
    Rejected(Reject),
}

impl Verdict {
    /// The JSON reply sent back to the device.
    pub fn to_json(self) -> std::string::String {
        match self {
            Verdict::Accepted { offset } => {
                std::format!("{{\"status\":\"accepted\",\"offset\":{offset}}}")
            }
            Verdict::Rejected(r) => {
                std::format!("{{\"status\":\"rejected\",\"reason\":\"{}\"}}", r.code())
            }
        }
    }
}

fn sample_of(msg: &utp::Utp<'_>) -> Sample {
    Sample {
        timestamp_ms: msg.timestamp_utc,
        lat: msg.position.lat,
        lon: msg.position.lon,
        alt_m: msg.position.alt_m,
        speed_ms: msg.kinematics.speed_ms,
        accel_ms2: msg.kinematics.accel_ms2,
    }
}

/// Bounded set of recently accepted `(device_id, timestamp)` pairs.
#[derive(Debug)]
struct Dedup {
    seen: HashSet<(std::string::String, i64)>,
    order: VecDeque<(std::string::String, i64)>,
    cap: usize,
}

impl Dedup {
    fn new(cap: usize) -> Self {
        Dedup {
            seen: HashSet::new(),
            order: VecDeque::new(),
            cap: cap.max(1),
        }
    }

    fn contains(&self, device: &str, ts: i64) -> bool {
        self.seen.contains(&(device.to_string(), ts))
    }

    fn insert(&mut self, device: &str, ts: i64) {
        let key = (device.to_string(), ts);
        if self.seen.insert(key.clone()) {
            self.order.push_back(key);
            while self.order.len() > self.cap {
                if let Some(old) = self.order.pop_front() {
                    self.seen.remove(&old);
                }
            }
        }
    }
}

/// Last accepted sample for one device. Held under that device's lock.
type DeviceSlot = Arc<Mutex<Option<Sample>>>;

/// The pipeline. Share it across connections with `Arc`.
pub struct Pipeline<S: Sink> {
    registry: Registry,
    limits: qf_lra::Limits,
    sink: S,
    /// Per-device last sample. The map lock is held only to find or create a slot.
    devices: Mutex<HashMap<std::string::String, DeviceSlot>>,
    /// Recently accepted (device, timestamp) pairs. Held only for set operations.
    dedup: Mutex<Dedup>,
    metrics: Metrics,
    clock: Option<ClockWindow>,
}

/// Allowed distance between a message's timestamp and server time.
#[derive(Debug, Clone, Copy)]
struct ClockWindow {
    max_skew_ms: i64,
    now_ms: fn() -> i64,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl<S: Sink> Pipeline<S> {
    /// Build a pipeline. `dedup_window` is the number of recent (device, timestamp) pairs remembered.
    pub fn new(registry: Registry, limits: qf_lra::Limits, sink: S, dedup_window: usize) -> Self {
        Pipeline {
            registry,
            limits,
            sink,
            devices: Mutex::new(HashMap::new()),
            dedup: Mutex::new(Dedup::new(dedup_window)),
            metrics: Metrics::default(),
            clock: None,
        }
    }

    /// Reject messages whose timestamp differs from `now_ms()` by more than `max_skew_ms`.
    ///
    /// Off by default, so library callers with fixed test timestamps are unaffected.
    /// The binary enables it with [`DEFAULT_MAX_SKEW_MS`] and [`system_now_ms`].
    /// The check runs after the signature, so only enrolled, signed messages get this verdict.
    pub fn with_time_window(mut self, max_skew_ms: i64, now_ms: fn() -> i64) -> Self {
        self.clock = Some(ClockWindow {
            max_skew_ms: max_skew_ms.max(0),
            now_ms,
        });
        self
    }

    /// Counters for this pipeline.
    pub fn metrics(&self) -> &Metrics {
        &self.metrics
    }

    /// Rebuild the dedup window and per-device last samples from `telemetry.validated`
    /// in `log`, so a restart does not reopen the replay and motion-check gap (decision D6).
    ///
    /// Only messages already accepted are replayed, so signatures are not checked again.
    /// Returns the number of records restored. Call once, before serving.
    pub fn recover_from(
        &self,
        log: &pyxis_broker::broker::Broker,
    ) -> Result<u64, pyxis_broker::BrokerError> {
        const BATCH: usize = 1024;
        let end = log.end_offset(TOPIC_VALIDATED)?;
        let mut next = 0u64;
        let mut restored = 0u64;
        while next < end {
            let batch = match log.read(TOPIC_VALIDATED, next, BATCH) {
                Ok(b) => b,
                // Retention removed the start of the log: resume from what is left.
                Err(pyxis_broker::BrokerError::Expired { earliest }) => {
                    next = earliest;
                    continue;
                }
                Err(e) => return Err(e),
            };
            if batch.is_empty() {
                break;
            }
            for m in &batch {
                if let Ok(text) = std::str::from_utf8(&m.payload) {
                    if self.restore_one(text) {
                        restored += 1;
                    }
                }
                next = m.offset + 1;
            }
        }
        Ok(restored)
    }

    fn restore_one(&self, text: &str) -> bool {
        let Ok(msg) = utp::decode(text) else {
            return false;
        };
        lock(&self.dedup).insert(msg.device_id, msg.timestamp_utc);
        *lock(&self.slot(msg.device_id)) = Some(sample_of(&msg));
        true
    }

    /// The per-device slot for `device`, created on first use.
    fn slot(&self, device: &str) -> DeviceSlot {
        let mut map = lock(&self.devices);
        match map.get(device) {
            Some(s) => Arc::clone(s),
            None => {
                let s: DeviceSlot = Arc::new(Mutex::new(None));
                map.insert(device.to_string(), Arc::clone(&s));
                s
            }
        }
    }

    /// Run the pipeline on one UTP text message.
    pub fn process(&self, text: &str) -> Verdict {
        let verdict = match self.check_and_publish(text) {
            Ok(offset) => Verdict::Accepted { offset },
            Err(r) => Verdict::Rejected(r),
        };
        match verdict {
            Verdict::Accepted { .. } => self.metrics.record_verdict("ACCEPTED"),
            Verdict::Rejected(r) => self.metrics.record_verdict(r.code()),
        }
        verdict
    }

    fn check_and_publish(&self, text: &str) -> Result<u64, Reject> {
        let msg = utp::decode(text).map_err(|_| Reject::Malformed)?;
        let keys = self
            .registry
            .keys_for(msg.device_id)
            .ok_or(Reject::UnknownDevice)?;
        let sig: [u8; sign::SIGNATURE_LEN] =
            sign::hex_decode(msg.signature).ok_or(Reject::BadSignature)?;

        let mut canonical = [0u8; utp::MAX_INPUT_LEN];
        let n = utp::encode(&msg, false, &mut canonical).map_err(|_| Reject::Malformed)?;
        let body = &canonical[..n];
        // Active keys first. A signature only a revoked key makes is reported as REVOKED.
        if !keys
            .iter()
            .any(|k| !k.revoked && sign::verify(&k.key, body, &sig))
        {
            if keys
                .iter()
                .any(|k| k.revoked && sign::verify(&k.key, body, &sig))
            {
                return Err(Reject::Revoked);
            }
            return Err(Reject::BadSignature);
        }

        if let Some(w) = self.clock {
            let skew = i128::from(msg.timestamp_utc) - i128::from((w.now_ms)());
            if skew.abs() > i128::from(w.max_skew_ms) {
                return Err(Reject::ClockSkew);
            }
        }

        let sample = sample_of(&msg);

        // Lock order: device slot, then dedup. Two submissions for one device are serialised here,
        // so the second one sees the first one's dedup entry.
        let slot = self.slot(msg.device_id);
        let mut last = lock(&slot);
        if lock(&self.dedup).contains(msg.device_id, msg.timestamp_utc) {
            return Err(Reject::Duplicate);
        }
        match qf_lra::check(last.as_ref(), &sample, &self.limits) {
            Reason::Accepted => {}
            r => return Err(Reject::Qf(r)),
        }
        let offset = self
            .sink
            .publish(TOPIC_VALIDATED, text.as_bytes())
            .map_err(|_| Reject::Storage)?;
        lock(&self.dedup).insert(msg.device_id, msg.timestamp_utc);
        *last = Some(sample);
        Ok(offset)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pyxis_core::sign::{public_key, sign as sign_bytes};
    use pyxis_core::utp::{DeviceType, Kinematics, Position, Utp, Validation};

    #[derive(Default)]
    struct MemSink {
        items: Mutex<Vec<std::string::String>>,
        fail: bool,
    }

    impl Sink for MemSink {
        fn publish(&self, topic: &str, payload: &[u8]) -> Result<u64, std::string::String> {
            assert_eq!(topic, TOPIC_VALIDATED);
            if self.fail {
                return Err("disk full".into());
            }
            let mut v = lock(&self.items);
            v.push(std::string::String::from_utf8(payload.to_vec()).unwrap());
            Ok(v.len() as u64 - 1)
        }
    }

    const SECRET: [u8; 32] = [42; 32];
    const DEV: &str = "dev-1";

    fn registry() -> Registry {
        let hex: std::string::String = public_key(&SECRET)
            .iter()
            .map(|b| std::format!("{b:02x}"))
            .collect();
        Registry::parse(&std::format!("{DEV} {hex}")).unwrap()
    }

    /// Build a signed UTP text the way a device would.
    fn signed_text(ts: i64, lat: f64, lon: f64, speed: f64) -> std::string::String {
        let base = Utp {
            device_id: DEV,
            device_type: DeviceType::MobileAndroid,
            timestamp_utc: ts,
            position: Position {
                lat,
                lon,
                alt_m: 10.0,
                hdop: 0.9,
            },
            kinematics: Kinematics {
                speed_ms: speed,
                heading_deg: 90.0,
                accel_ms2: 0.0,
            },
            validation: Validation {
                qf_lra_passed: true,
                spoofing_risk_score: 0.0,
            },
            signature: "",
        };
        let mut buf = [0u8; utp::MAX_INPUT_LEN];
        let n = utp::encode(&base, false, &mut buf).unwrap();
        let sig = sign_bytes(&SECRET, &buf[..n]);
        let mut hex = [0u8; 128];
        sign::hex_encode(&sig, &mut hex).unwrap();
        let sig_hex = std::str::from_utf8(&hex).unwrap();
        let signed = Utp {
            signature: sig_hex,
            ..base
        };
        let n = utp::encode(&signed, true, &mut buf).unwrap();
        std::string::String::from_utf8(buf[..n].to_vec()).unwrap()
    }

    fn pipeline(sink: MemSink) -> Pipeline<MemSink> {
        Pipeline::new(registry(), qf_lra::DEFAULT_LIMITS, sink, 1000)
    }

    #[test]
    fn accepts_valid_signed_message_and_publishes_as_received() {
        let p = pipeline(MemSink::default());
        let t = signed_text(1_000, -36.8485, 174.7633, 0.0);
        assert_eq!(p.process(&t), Verdict::Accepted { offset: 0 });
        assert_eq!(lock(&p.sink.items)[0], t);
    }

    #[test]
    fn rejects_unknown_device_bad_signature_duplicates_and_motion() {
        let p = pipeline(MemSink::default());
        let good = signed_text(1_000, -36.8485, 174.7633, 0.0);

        let unknown = good.replace(DEV, "dev-9");
        assert_eq!(
            p.process(&unknown),
            Verdict::Rejected(Reject::UnknownDevice)
        );

        let tampered = good.replace("\"lat\":-36.8485000", "\"lat\":-36.8486000");
        assert_eq!(
            p.process(&tampered),
            Verdict::Rejected(Reject::BadSignature)
        );

        assert_eq!(p.process("{not json"), Verdict::Rejected(Reject::Malformed));

        assert!(matches!(p.process(&good), Verdict::Accepted { .. }));
        assert_eq!(p.process(&good), Verdict::Rejected(Reject::Duplicate));

        // Five kilometres in one second: implied speed far above the limit.
        let teleport = signed_text(2_000, -36.8485, 174.8100, 0.0);
        assert_eq!(
            p.process(&teleport),
            Verdict::Rejected(Reject::Qf(Reason::ImpliedSpeed))
        );
    }

    #[test]
    fn storage_failure_is_reported_and_not_remembered() {
        let p = pipeline(MemSink {
            items: Mutex::new(vec![]),
            fail: true,
        });
        let t = signed_text(1_000, 0.0, 0.0, 0.0);
        assert_eq!(p.process(&t), Verdict::Rejected(Reject::Storage));
        // Not recorded as seen, so a retry after recovery is not a duplicate.
        assert!(!lock(&p.dedup).contains(DEV, 1_000));
    }

    #[test]
    fn concurrent_copies_of_one_message_are_published_once() {
        let p = Arc::new(pipeline(MemSink::default()));
        let text = signed_text(1_000, -36.8485, 174.7633, 0.0);
        let handles: Vec<_> = (0..8)
            .map(|_| {
                let p = Arc::clone(&p);
                let text = text.clone();
                std::thread::spawn(move || p.process(&text))
            })
            .collect();
        let verdicts: Vec<Verdict> = handles.into_iter().map(|h| h.join().unwrap()).collect();
        let accepted = verdicts
            .iter()
            .filter(|v| matches!(v, Verdict::Accepted { .. }))
            .count();
        assert_eq!(accepted, 1, "{verdicts:?}");
        assert!(verdicts.iter().all(|v| matches!(
            v,
            Verdict::Accepted { .. } | Verdict::Rejected(Reject::Duplicate)
        )));
        assert_eq!(lock(&p.sink.items).len(), 1);
    }

    #[test]
    fn verdict_json_shape() {
        assert_eq!(
            Verdict::Accepted { offset: 7 }.to_json(),
            "{\"status\":\"accepted\",\"offset\":7}"
        );
        assert_eq!(
            Verdict::Rejected(Reject::Qf(Reason::Speed)).to_json(),
            "{\"status\":\"rejected\",\"reason\":\"SPEED\"}"
        );
    }

    #[test]
    fn dedup_window_evicts_oldest() {
        let mut d = Dedup::new(2);
        d.insert("a", 1);
        d.insert("a", 2);
        d.insert("a", 3);
        assert!(!d.contains("a", 1));
        assert!(d.contains("a", 2) && d.contains("a", 3));
    }

    #[test]
    fn steady_track_is_accepted_in_order() {
        let p = pipeline(MemSink::default());
        for ts in 0..20i64 {
            let t = signed_text(ts * 1000, -36.85, 174.76, 0.0);
            assert_eq!(p.process(&t), Verdict::Accepted { offset: ts as u64 });
        }
    }

    const NOW: i64 = 1_800_000_000_000;

    fn fixed_now() -> i64 {
        NOW
    }

    #[test]
    fn clock_window_rejects_timestamps_far_from_server_time() {
        let p = pipeline(MemSink::default()).with_time_window(DEFAULT_MAX_SKEW_MS, fixed_now);
        // Six minutes in the past and in the future: outside the five-minute window.
        let past = signed_text(NOW - 360_000, -36.85, 174.76, 0.0);
        let future = signed_text(NOW + 360_000, -36.85, 174.76, 0.0);
        assert_eq!(p.process(&past), Verdict::Rejected(Reject::ClockSkew));
        assert_eq!(p.process(&future), Verdict::Rejected(Reject::ClockSkew));
        // A fixed 1970-era timestamp is also far outside.
        let epoch = signed_text(1_000, -36.85, 174.76, 0.0);
        assert_eq!(p.process(&epoch), Verdict::Rejected(Reject::ClockSkew));
    }

    #[test]
    fn clock_window_accepts_timestamps_inside_the_window() {
        let p = pipeline(MemSink::default()).with_time_window(DEFAULT_MAX_SKEW_MS, fixed_now);
        let now = signed_text(NOW, -36.85, 174.76, 0.0);
        assert!(matches!(p.process(&now), Verdict::Accepted { .. }));
        // Just inside the edge. A fresh pipeline, so the motion check has no earlier sample to compare.
        let edge = pipeline(MemSink::default()).with_time_window(DEFAULT_MAX_SKEW_MS, fixed_now);
        let late = signed_text(NOW + 299_000, -36.85, 174.76, 0.0);
        assert!(matches!(edge.process(&late), Verdict::Accepted { .. }));
    }

    #[test]
    fn clock_window_is_off_by_default() {
        let p = pipeline(MemSink::default());
        let epoch = signed_text(1_000, -36.85, 174.76, 0.0);
        assert!(matches!(p.process(&epoch), Verdict::Accepted { .. }));
    }

    #[test]
    fn clock_skew_code_is_stable() {
        assert_eq!(Reject::ClockSkew.code(), "CLOCK_SKEW");
    }
}
