// Copyright (c) 2026 TPT Solutions
// SPDX-License-Identifier: MIT OR Apache-2.0
//! Spoofing risk scorer (initial heuristic).
//!
//! Three signals, each mapped to [0, 1]:
//! * **jump**: the displacement since the previous fix implies a speed well
//!   above what the reported speeds allow (teleport or position drag-off);
//! * **hdop**: poor satellite geometry raises the score;
//! * **heading**: the reported heading disagrees with the direction of motion
//!   while the receiver is moving.
//!
//! Output fills `validation.spoofing_risk_score` in UTP. The weights are a
//! starting point and will be tuned against recorded traces (Phase 0 test vectors).

use crate::geo::{haversine_m, initial_bearing_deg};

/// One fix as seen by the scorer.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Fix {
    /// UTC timestamp, milliseconds.
    pub timestamp_ms: i64,
    /// Latitude, decimal degrees.
    pub lat: f64,
    /// Longitude, decimal degrees.
    pub lon: f64,
    /// Reported speed, m/s.
    pub speed_ms: f64,
    /// Reported heading, degrees true.
    pub heading_deg: f64,
    /// Reported horizontal dilution of precision.
    pub hdop: f64,
}

/// Weights for the three signals. They sum to 1.0.
const W_JUMP: f64 = 0.60;
const W_HDOP: f64 = 0.15;
const W_HEADING: f64 = 0.25;

/// Stateful scorer. Feed fixes in time order.
#[derive(Debug, Clone, Copy, Default)]
pub struct Scorer {
    prev: Option<Fix>,
}

fn clamp01(x: f64) -> f64 {
    if x.is_nan() {
        1.0
    } else {
        x.clamp(0.0, 1.0)
    }
}

/// Smallest absolute difference between two bearings, in degrees [0, 180].
fn angle_diff(a: f64, b: f64) -> f64 {
    let raw = a - b;
    let d = raw - 360.0 * libm::floor(raw / 360.0);
    if d > 180.0 {
        360.0 - d
    } else {
        d
    }
}

impl Scorer {
    /// A scorer with no history.
    pub fn new() -> Self {
        Scorer { prev: None }
    }

    /// Score `fix` against the previous fix and remember it. Returns a value in [0, 1].
    pub fn score(&mut self, fix: &Fix) -> f64 {
        let total = match self.prev {
            None => clamp01(W_HDOP * hdop_signal(fix.hdop)),
            Some(prev) => {
                let dt_s = (fix.timestamp_ms - prev.timestamp_ms) as f64 / 1000.0;
                let (jump, heading) = if dt_s > 0.0 {
                    let implied = haversine_m(prev.lat, prev.lon, fix.lat, fix.lon) / dt_s;
                    let expected = prev.speed_ms.max(fix.speed_ms) * 1.5 + 2.0;
                    let jump = clamp01((implied / expected - 1.0) / 3.0);
                    let heading = if implied > 2.0 && fix.speed_ms > 2.0 {
                        let bearing = initial_bearing_deg(prev.lat, prev.lon, fix.lat, fix.lon);
                        clamp01((angle_diff(bearing, fix.heading_deg) - 45.0) / 90.0)
                    } else {
                        0.0
                    };
                    (jump, heading)
                } else {
                    // Duplicate or out-of-order timestamps are treated as maximally suspicious.
                    (1.0, 0.0)
                };
                clamp01(W_JUMP * jump + W_HDOP * hdop_signal(fix.hdop) + W_HEADING * heading)
            }
        };
        self.prev = Some(*fix);
        total
    }
}

/// HDOP of 1 or better is 0; 10 or worse is 1.
fn hdop_signal(hdop: f64) -> f64 {
    clamp01((hdop - 1.0) / 9.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fix(ts: i64, lat: f64, lon: f64, speed: f64, heading: f64, hdop: f64) -> Fix {
        Fix {
            timestamp_ms: ts,
            lat,
            lon,
            speed_ms: speed,
            heading_deg: heading,
            hdop,
        }
    }

    #[test]
    fn steady_walk_scores_low() {
        let mut sc = Scorer::new();
        let mut lon = 174.7633;
        let mut worst: f64 = 0.0;
        for i in 0..60 {
            lon += 1.4 / (111_195.0 * (-36.85f64).to_radians().cos());
            let f = fix(i * 1000, -36.85, lon, 1.4, 90.0, 0.9);
            worst = worst.max(sc.score(&f));
        }
        assert!(worst < 0.05, "worst={worst}");
    }

    #[test]
    fn teleport_scores_high() {
        let mut sc = Scorer::new();
        sc.score(&fix(0, -36.85, 174.76, 1.4, 90.0, 0.9));
        let s = sc.score(&fix(1000, -36.85, 174.81, 1.4, 90.0, 0.9));
        assert!(s >= 0.59, "score={s}");
    }

    #[test]
    fn heading_mismatch_raises_score() {
        let mut sc = Scorer::new();
        sc.score(&fix(0, -36.85, 174.76, 10.0, 0.0, 0.9));
        // Moving east (about 10 m/s) while reporting due north.
        let lon = 174.76 + 10.0 / (111_195.0 * (-36.85f64).to_radians().cos());
        let s = sc.score(&fix(1000, -36.85, lon, 10.0, 0.0, 0.9));
        // A 90 degree mismatch scores 0.5 on the heading signal, weighted 0.25.
        assert!((s - 0.125).abs() < 1e-3, "score={s}");
    }

    #[test]
    fn poor_hdop_raises_score_without_history() {
        let mut sc = Scorer::new();
        assert_eq!(sc.score(&fix(0, 0.0, 0.0, 0.0, 0.0, 1.0)), 0.0);
        assert!((sc.score(&fix(1000, 0.0, 0.0, 0.0, 0.0, 10.0)) - 0.15).abs() < 1e-9);
    }

    #[test]
    fn output_is_always_in_unit_interval() {
        let mut sc = Scorer::new();
        for i in 0..200 {
            let s = sc.score(&fix(
                i * 500,
                (i as f64) * 0.01,
                -(i as f64) * 0.02,
                300.0,
                720.0,
                99.0,
            ));
            assert!((0.0..=1.0).contains(&s), "s={s}");
        }
    }
}
