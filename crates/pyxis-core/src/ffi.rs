// Copyright (c) 2026 TPT Solutions
// SPDX-License-Identifier: MIT OR Apache-2.0
//! C ABI for the mobile SDK. The header is `mobile/include/pyxis.h`, and a test
//! checks that the two agree.
#![allow(unsafe_code)]

use crate::{geo, qf_lra};

/// ABI version. Increment on any change to the functions or structs below.
pub const ABI_VERSION: u32 = 1;

/// Sample layout shared with C. Field order and types must match `pyxis.h`.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PyxisSample {
    /// UTC milliseconds.
    pub timestamp_ms: i64,
    /// Latitude, degrees.
    pub lat: f64,
    /// Longitude, degrees.
    pub lon: f64,
    /// Altitude, metres.
    pub alt_m: f64,
    /// Speed, m/s.
    pub speed_ms: f64,
    /// Acceleration, m/s².
    pub accel_ms2: f64,
}

impl From<&PyxisSample> for qf_lra::Sample {
    fn from(s: &PyxisSample) -> Self {
        qf_lra::Sample {
            timestamp_ms: s.timestamp_ms,
            lat: s.lat,
            lon: s.lon,
            alt_m: s.alt_m,
            speed_ms: s.speed_ms,
            accel_ms2: s.accel_ms2,
        }
    }
}

/// Returns [`ABI_VERSION`].
#[no_mangle]
pub extern "C" fn pyxis_abi_version() -> u32 {
    ABI_VERSION
}

/// Haversine distance in metres.
#[no_mangle]
pub extern "C" fn pyxis_haversine_m(lat1: f64, lon1: f64, lat2: f64, lon2: f64) -> f64 {
    geo::haversine_m(lat1, lon1, lat2, lon2)
}

/// Vincenty distance in metres. Returns a negative value if the iteration does not converge.
#[no_mangle]
pub extern "C" fn pyxis_vincenty_m(lat1: f64, lon1: f64, lat2: f64, lon2: f64) -> f64 {
    geo::vincenty_inverse(lat1, lon1, lat2, lon2).unwrap_or(-1.0)
}

/// Check one sample against the default limits. Returns a [`qf_lra::Reason`] code (0 = accepted),
/// or -1 if `sample` is null.
///
/// # Safety
/// `sample` must be null or point to a valid `PyxisSample`.
#[no_mangle]
pub unsafe extern "C" fn pyxis_check_sample(sample: *const PyxisSample) -> i32 {
    if sample.is_null() {
        return -1;
    }
    let s = qf_lra::Sample::from(&*sample);
    qf_lra::check_sample(&s, &qf_lra::DEFAULT_LIMITS) as i32
}

/// Check the transition from `prev` to `next` with the default limits.
/// `prev` may be null, in which case only `next` is checked. Returns a reason code, or -1 if
/// `next` is null.
///
/// # Safety
/// Non-null pointers must point to valid `PyxisSample` values.
#[no_mangle]
pub unsafe extern "C" fn pyxis_check_transition(
    prev: *const PyxisSample,
    next: *const PyxisSample,
) -> i32 {
    if next.is_null() {
        return -1;
    }
    let next = qf_lra::Sample::from(&*next);
    let prev = if prev.is_null() {
        None
    } else {
        Some(qf_lra::Sample::from(&*prev))
    };
    qf_lra::check(prev.as_ref(), &next, &qf_lra::DEFAULT_LIMITS) as i32
}
