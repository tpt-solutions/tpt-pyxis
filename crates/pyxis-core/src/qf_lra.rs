// Copyright (c) 2026 TPT Solutions
// SPDX-License-Identifier: MIT OR Apache-2.0
//! QF_LRA constraint checks (runtime form).
//!
//! Each constraint is linear in the real-valued inputs once the geodesic
//! distance is treated as an input: speed, acceleration, timestamp deltas,
//! coordinate range and altitude range. Phase 3 encodes the same constraints
//! as SMT-LIB; the bounds here are the single source of truth for both.

use crate::geo::haversine_m;

/// One telemetry sample, in the units used by the UTP payload.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sample {
    /// UTC timestamp, milliseconds since the Unix epoch.
    pub timestamp_ms: i64,
    /// Latitude, decimal degrees.
    pub lat: f64,
    /// Longitude, decimal degrees.
    pub lon: f64,
    /// Altitude, metres.
    pub alt_m: f64,
    /// Reported speed over ground, m/s.
    pub speed_ms: f64,
    /// Reported acceleration, m/s².
    pub accel_ms2: f64,
}

/// Physical bounds.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Limits {
    /// Maximum speed, m/s.
    pub max_speed_ms: f64,
    /// Maximum acceleration magnitude, m/s².
    pub max_accel_ms2: f64,
    /// Minimum gap between consecutive samples, ms (exclusive of zero).
    pub min_dt_ms: i64,
    /// Maximum gap between consecutive samples, ms.
    pub max_dt_ms: i64,
    /// Lowest permitted altitude, metres.
    pub alt_min_m: f64,
    /// Highest permitted altitude, metres.
    pub alt_max_m: f64,
}

/// Default bounds: 90 m/s (about 324 km/h), 25 m/s² (about 2.5 g), samples 1 ms to 60 s apart,
/// altitude from -500 m to 9000 m.
pub const DEFAULT_LIMITS: Limits = Limits {
    max_speed_ms: 90.0,
    max_accel_ms2: 25.0,
    min_dt_ms: 1,
    max_dt_ms: 60_000,
    alt_min_m: -500.0,
    alt_max_m: 9_000.0,
};

/// Outcome of a check. `Accepted` is zero; other values are rejection reasons.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(i32)]
pub enum Reason {
    /// All constraints hold.
    Accepted = 0,
    /// A value is NaN or infinite.
    NonFinite = 1,
    /// Latitude outside -90..=90.
    LatRange = 2,
    /// Longitude outside -180..=180.
    LonRange = 3,
    /// Altitude outside the configured band.
    AltRange = 4,
    /// Reported speed above the limit, or negative.
    Speed = 5,
    /// Reported acceleration above the limit.
    Accel = 6,
    /// Timestamp did not increase relative to the previous sample.
    TimeNotIncreasing = 7,
    /// Gap between samples outside the configured band.
    TimestampDelta = 8,
    /// Displacement between samples implies a speed above the limit.
    ImpliedSpeed = 9,
    /// Speed changed faster than the acceleration limit allows.
    SpeedChange = 10,
}

impl Reason {
    /// Stable string code used on the wire and in logs.
    pub fn as_str(self) -> &'static str {
        match self {
            Reason::Accepted => "ACCEPTED",
            Reason::NonFinite => "NON_FINITE",
            Reason::LatRange => "LAT_RANGE",
            Reason::LonRange => "LON_RANGE",
            Reason::AltRange => "ALT_RANGE",
            Reason::Speed => "SPEED",
            Reason::Accel => "ACCEL",
            Reason::TimeNotIncreasing => "TIME_NOT_INCREASING",
            Reason::TimestampDelta => "TIMESTAMP_DELTA",
            Reason::ImpliedSpeed => "IMPLIED_SPEED",
            Reason::SpeedChange => "SPEED_CHANGE",
        }
    }
}

/// Constraints on a single sample, independent of its neighbours.
pub fn check_sample(s: &Sample, lim: &Limits) -> Reason {
    let values = [s.lat, s.lon, s.alt_m, s.speed_ms, s.accel_ms2];
    if values.iter().any(|v| !v.is_finite()) {
        return Reason::NonFinite;
    }
    if !(-90.0..=90.0).contains(&s.lat) {
        return Reason::LatRange;
    }
    if !(-180.0..=180.0).contains(&s.lon) {
        return Reason::LonRange;
    }
    if s.alt_m < lim.alt_min_m || s.alt_m > lim.alt_max_m {
        return Reason::AltRange;
    }
    if s.speed_ms < 0.0 || s.speed_ms > lim.max_speed_ms {
        return Reason::Speed;
    }
    if s.accel_ms2.abs() > lim.max_accel_ms2 {
        return Reason::Accel;
    }
    Reason::Accepted
}

/// Constraints linking a sample to its predecessor: timestamp order and gap,
/// displacement-implied speed, and speed change rate.
pub fn check_transition(prev: &Sample, next: &Sample, lim: &Limits) -> Reason {
    let dt_ms = next.timestamp_ms - prev.timestamp_ms;
    if dt_ms <= 0 {
        return Reason::TimeNotIncreasing;
    }
    if dt_ms < lim.min_dt_ms || dt_ms > lim.max_dt_ms {
        return Reason::TimestampDelta;
    }
    let dt_s = dt_ms as f64 / 1000.0;
    let distance = haversine_m(prev.lat, prev.lon, next.lat, next.lon);
    if distance / dt_s > lim.max_speed_ms {
        return Reason::ImpliedSpeed;
    }
    if (next.speed_ms - prev.speed_ms).abs() / dt_s > lim.max_accel_ms2 {
        return Reason::SpeedChange;
    }
    Reason::Accepted
}

/// Run all checks for a sample and, if a predecessor is given, the transition.
pub fn check(prev: Option<&Sample>, next: &Sample, lim: &Limits) -> Reason {
    match check_sample(next, lim) {
        Reason::Accepted => match prev {
            Some(p) => check_transition(p, next, lim),
            None => Reason::Accepted,
        },
        r => r,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(ts: i64, lat: f64, lon: f64, speed: f64) -> Sample {
        Sample {
            timestamp_ms: ts,
            lat,
            lon,
            alt_m: 10.0,
            speed_ms: speed,
            accel_ms2: 0.0,
        }
    }

    #[test]
    fn single_sample_bounds() {
        let lim = DEFAULT_LIMITS;
        assert_eq!(
            check_sample(&s(0, -36.8, 174.7, 10.0), &lim),
            Reason::Accepted
        );
        assert_eq!(check_sample(&s(0, 91.0, 0.0, 0.0), &lim), Reason::LatRange);
        assert_eq!(check_sample(&s(0, 0.0, 181.0, 0.0), &lim), Reason::LonRange);
        assert_eq!(check_sample(&s(0, 0.0, 0.0, 91.0), &lim), Reason::Speed);
        assert_eq!(check_sample(&s(0, 0.0, 0.0, -1.0), &lim), Reason::Speed);
        assert_eq!(
            check_sample(&s(0, f64::NAN, 0.0, 0.0), &lim),
            Reason::NonFinite
        );
        let mut high = s(0, 0.0, 0.0, 1.0);
        high.alt_m = 9001.0;
        assert_eq!(check_sample(&high, &lim), Reason::AltRange);
        let mut hard = s(0, 0.0, 0.0, 1.0);
        hard.accel_ms2 = -30.0;
        assert_eq!(check_sample(&hard, &lim), Reason::Accel);
    }

    #[test]
    fn timestamp_order_and_gap() {
        let lim = DEFAULT_LIMITS;
        let a = s(1_000, -36.8, 174.7, 1.0);
        assert_eq!(
            check_transition(&a, &s(1_000, -36.8, 174.7, 1.0), &lim),
            Reason::TimeNotIncreasing
        );
        assert_eq!(
            check_transition(&a, &s(999, -36.8, 174.7, 1.0), &lim),
            Reason::TimeNotIncreasing
        );
        assert_eq!(
            check_transition(&a, &s(1_000 + 120_000, -36.8, 174.7, 1.0), &lim),
            Reason::TimestampDelta
        );
    }

    #[test]
    fn teleport_implies_speed_violation() {
        // Roughly 5 km in one second.
        let a = s(0, -36.8485, 174.7633, 1.0);
        let b = s(1_000, -36.8485, 174.8100, 1.0);
        assert_eq!(
            check_transition(&a, &b, &DEFAULT_LIMITS),
            Reason::ImpliedSpeed
        );
    }

    #[test]
    fn plausible_motion_passes() {
        // About 10 m/s north for 1 s.
        let a = s(0, -36.8485, 174.7633, 10.0);
        let b = s(1_000, -36.8485 + 10.0 / 111_195.0, 174.7633, 10.5);
        assert_eq!(check_transition(&a, &b, &DEFAULT_LIMITS), Reason::Accepted);
    }

    #[test]
    fn speed_jump_is_rejected() {
        let a = s(0, 0.0, 0.0, 0.0);
        let b = s(1_000, 0.0, 0.0, 60.0);
        assert_eq!(
            check_transition(&a, &b, &DEFAULT_LIMITS),
            Reason::SpeedChange
        );
    }

    #[test]
    fn combined_check_short_circuits_on_sample_failure() {
        let a = s(0, 0.0, 0.0, 0.0);
        let bad = s(1_000, 95.0, 0.0, 0.0);
        assert_eq!(check(Some(&a), &bad, &DEFAULT_LIMITS), Reason::LatRange);
        assert_eq!(check(None, &a, &DEFAULT_LIMITS), Reason::Accepted);
    }
}
