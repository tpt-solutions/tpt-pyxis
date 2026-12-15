// Copyright (c) 2026 TPT Solutions
// SPDX-License-Identifier: MIT OR Apache-2.0
//! C ABI for the mobile SDK. The header is `mobile/include/pyxis.h`, and a test
//! checks that the two agree.
#![allow(unsafe_code)]

use core::ffi::{c_char, CStr};

use crate::{geo, qf_lra, sign, utp};

/// ABI version. Increment on any change to the functions or structs below.
/// Version 2 added `PyxisUtp` and the UTP functions. Version 3 added the Ed25519 functions.
pub const ABI_VERSION: u32 = 3;

/// Error codes returned by the UTP functions (negative, so a length can be returned on success).
pub const PYXIS_UTP_ERR_NULL: i32 = -1;
/// The output buffer is too small.
pub const PYXIS_UTP_ERR_BUFFER_FULL: i32 = -3;
/// A field is invalid: device id, device type, a non-finite number, or a malformed signature.
pub const PYXIS_UTP_ERR_INVALID: i32 = -4;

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

/// One UTP document, without its signature. Field order and types must match `pyxis.h`.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct PyxisUtp {
    /// NUL-terminated device id, 1 to 64 characters from `[A-Za-z0-9_:-]`.
    pub device_id: *const c_char,
    /// 0 = mobile_ios, 1 = mobile_android, 2 = esp32_tracker.
    pub device_type: i32,
    /// UTC milliseconds since the Unix epoch.
    pub timestamp_utc: i64,
    /// Latitude, degrees.
    pub lat: f64,
    /// Longitude, degrees.
    pub lon: f64,
    /// Altitude, metres.
    pub alt_m: f64,
    /// Horizontal dilution of precision.
    pub hdop: f64,
    /// Speed over ground, m/s.
    pub speed_ms: f64,
    /// Heading, degrees true.
    pub heading_deg: f64,
    /// Acceleration, m/s².
    pub accel_ms2: f64,
    /// Non-zero if the device's own QF_LRA checks passed.
    pub qf_lra_passed: i32,
    /// Spoofing risk in [0, 1].
    pub spoofing_risk_score: f64,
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

/// Builds a `utp::Utp` from the C struct. `signature` is only used when encoding a signed document.
///
/// # Safety
/// `u.device_id` must be null or a valid NUL-terminated string.
unsafe fn utp_from_c<'a>(u: &PyxisUtp, signature: &'a str) -> Result<utp::Utp<'a>, i32> {
    if u.device_id.is_null() {
        return Err(PYXIS_UTP_ERR_NULL);
    }
    let device_id = CStr::from_ptr(u.device_id)
        .to_str()
        .map_err(|_| PYXIS_UTP_ERR_INVALID)?;
    let device_type = match u.device_type {
        0 => utp::DeviceType::MobileIos,
        1 => utp::DeviceType::MobileAndroid,
        2 => utp::DeviceType::Esp32Tracker,
        _ => return Err(PYXIS_UTP_ERR_INVALID),
    };
    Ok(utp::Utp {
        device_id,
        device_type,
        timestamp_utc: u.timestamp_utc,
        position: utp::Position {
            lat: u.lat,
            lon: u.lon,
            alt_m: u.alt_m,
            hdop: u.hdop,
        },
        kinematics: utp::Kinematics {
            speed_ms: u.speed_ms,
            heading_deg: u.heading_deg,
            accel_ms2: u.accel_ms2,
        },
        validation: utp::Validation {
            qf_lra_passed: u.qf_lra_passed != 0,
            spoofing_risk_score: u.spoofing_risk_score,
        },
        signature,
    })
}

fn utp_result(r: Result<usize, utp::UtpError>) -> i32 {
    match r {
        Ok(n) => i32::try_from(n).unwrap_or(PYXIS_UTP_ERR_BUFFER_FULL),
        Err(utp::UtpError::BufferFull) => PYXIS_UTP_ERR_BUFFER_FULL,
        Err(_) => PYXIS_UTP_ERR_INVALID,
    }
}

/// Writes the canonical bytes that a device signs (the UTP document without its signature).
/// Returns the number of bytes written, or a negative `PYXIS_UTP_ERR_*` code.
///
/// # Safety
/// `u` must point to a valid `PyxisUtp`. `out` must point to `cap` writable bytes.
#[no_mangle]
pub unsafe extern "C" fn pyxis_utp_signing_input(u: *const PyxisUtp, out: *mut u8, cap: usize) -> i32 {
    if u.is_null() || out.is_null() {
        return PYXIS_UTP_ERR_NULL;
    }
    let doc = match utp_from_c(&*u, "") {
        Ok(d) => d,
        Err(code) => return code,
    };
    let buf = core::slice::from_raw_parts_mut(out, cap);
    utp_result(utp::encode(&doc, false, buf))
}

/// Writes the signed UTP document. `signature_hex` points to 128 lowercase hex characters
/// (the Ed25519 signature of the bytes from [`pyxis_utp_signing_input`]). Returns the number of
/// bytes written, or a negative `PYXIS_UTP_ERR_*` code.
///
/// # Safety
/// `u` must point to a valid `PyxisUtp`. `signature_hex` must point to 128 readable bytes.
/// `out` must point to `cap` writable bytes.
#[no_mangle]
pub unsafe extern "C" fn pyxis_utp_encode_signed(
    u: *const PyxisUtp,
    signature_hex: *const u8,
    out: *mut u8,
    cap: usize,
) -> i32 {
    if u.is_null() || signature_hex.is_null() || out.is_null() {
        return PYXIS_UTP_ERR_NULL;
    }
    let sig_bytes = core::slice::from_raw_parts(signature_hex, utp::SIGNATURE_HEX_LEN);
    let sig = match core::str::from_utf8(sig_bytes) {
        Ok(s) => s,
        Err(_) => return PYXIS_UTP_ERR_INVALID,
    };
    let doc = match utp_from_c(&*u, sig) {
        Ok(d) => d,
        Err(code) => return code,
    };
    let buf = core::slice::from_raw_parts_mut(out, cap);
    utp_result(utp::encode(&doc, true, buf))
}

/// Derives the 32-byte Ed25519 public key from a 32-byte secret seed. Returns 0 on success, or
/// `PYXIS_UTP_ERR_NULL` if a pointer is null.
///
/// # Safety
/// `seed` must point to 32 readable bytes and `out_public` to 32 writable bytes.
#[no_mangle]
pub unsafe extern "C" fn pyxis_ed25519_public_key(seed: *const u8, out_public: *mut u8) -> i32 {
    if seed.is_null() || out_public.is_null() {
        return PYXIS_UTP_ERR_NULL;
    }
    let seed = &*(seed as *const [u8; sign::SECRET_KEY_LEN]);
    let public = sign::public_key(seed);
    core::ptr::copy_nonoverlapping(public.as_ptr(), out_public, sign::PUBLIC_KEY_LEN);
    0
}

/// Signs `msg_len` bytes at `msg` with the 32-byte seed, writing the 64-byte signature to
/// `out_sig`. Returns 0 on success, or `PYXIS_UTP_ERR_NULL` if a pointer is null.
///
/// # Safety
/// `seed` must point to 32 readable bytes, `msg` to `msg_len` readable bytes, and `out_sig` to
/// 64 writable bytes.
#[no_mangle]
pub unsafe extern "C" fn pyxis_ed25519_sign(
    seed: *const u8,
    msg: *const u8,
    msg_len: usize,
    out_sig: *mut u8,
) -> i32 {
    if seed.is_null() || msg.is_null() || out_sig.is_null() {
        return PYXIS_UTP_ERR_NULL;
    }
    let seed = &*(seed as *const [u8; sign::SECRET_KEY_LEN]);
    let msg = core::slice::from_raw_parts(msg, msg_len);
    let sig = sign::sign(seed, msg);
    core::ptr::copy_nonoverlapping(sig.as_ptr(), out_sig, sign::SIGNATURE_LEN);
    0
}

/// Verifies an Ed25519 signature (strict: rejects non-canonical and small-order encodings).
/// Returns 1 if valid, 0 if not, or `PYXIS_UTP_ERR_NULL` if a pointer is null.
///
/// # Safety
/// `public` must point to 32 readable bytes, `msg` to `msg_len` readable bytes, and `sig` to 64
/// readable bytes.
#[no_mangle]
pub unsafe extern "C" fn pyxis_ed25519_verify(
    public: *const u8,
    msg: *const u8,
    msg_len: usize,
    sig: *const u8,
) -> i32 {
    if public.is_null() || msg.is_null() || sig.is_null() {
        return PYXIS_UTP_ERR_NULL;
    }
    let public = &*(public as *const [u8; sign::PUBLIC_KEY_LEN]);
    let sig = &*(sig as *const [u8; sign::SIGNATURE_LEN]);
    let msg = core::slice::from_raw_parts(msg, msg_len);
    i32::from(sign::verify(public, msg, sig))
}
