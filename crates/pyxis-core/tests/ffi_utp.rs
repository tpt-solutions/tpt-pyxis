// Copyright (c) 2026 TPT Solutions
// SPDX-License-Identifier: MIT OR Apache-2.0
//! The UTP C ABI round trip: signing input, signature, signed document, decode, verify.
#![cfg(all(feature = "ffi", feature = "sign"))]
#![allow(unsafe_code)]

use std::ffi::CString;

use pyxis_core::ffi::{
    pyxis_utp_encode_signed, pyxis_utp_signing_input, PyxisUtp, PYXIS_UTP_ERR_BUFFER_FULL,
    PYXIS_UTP_ERR_INVALID, PYXIS_UTP_ERR_NULL,
};
use pyxis_core::{sign, utp};

fn sample_doc(device_id: &CString) -> PyxisUtp {
    PyxisUtp {
        device_id: device_id.as_ptr(),
        device_type: 1,
        timestamp_utc: 1_765_843_200_123,
        lat: -36.848_5,
        lon: 174.763_3,
        alt_m: 20.0,
        hdop: 1.0,
        speed_ms: 10.0,
        heading_deg: 90.0,
        accel_ms2: 0.0,
        qf_lra_passed: 1,
        spoofing_risk_score: 0.0,
    }
}

fn signing_input(doc: &PyxisUtp, cap: usize) -> Result<Vec<u8>, i32> {
    let mut buf = vec![0u8; cap];
    let n = unsafe { pyxis_utp_signing_input(doc, buf.as_mut_ptr(), buf.len()) };
    if n < 0 {
        return Err(n);
    }
    buf.truncate(n as usize);
    Ok(buf)
}

#[test]
fn signed_document_round_trips_and_verifies() {
    let id = CString::new("android-test-01").unwrap();
    let doc = sample_doc(&id);

    let input = signing_input(&doc, 4096).expect("signing input");
    assert!(!input.is_empty());
    assert!(
        !String::from_utf8_lossy(&input).contains("\"signature\""),
        "signing input must omit the signature member"
    );

    let secret = [7u8; sign::SECRET_KEY_LEN];
    let public = sign::public_key(&secret);
    let sig = sign::sign(&secret, &input);
    let mut sig_hex = [0u8; 128];
    assert_eq!(sign::hex_encode(&sig, &mut sig_hex), Some(128));

    let mut out = vec![0u8; 4096];
    let n = unsafe {
        pyxis_utp_encode_signed(&doc, sig_hex.as_ptr(), out.as_mut_ptr(), out.len())
    };
    assert!(n > 0, "encode_signed returned {n}");
    let text = std::str::from_utf8(&out[..n as usize]).unwrap();

    // A verifier decodes the document, re-encodes it without the signature, and verifies.
    let decoded = utp::decode(text).expect("decode");
    assert_eq!(decoded.device_id, "android-test-01");
    assert_eq!(decoded.timestamp_utc, 1_765_843_200_123);
    let mut again = vec![0u8; 4096];
    let m = utp::encode(&decoded, false, &mut again).expect("re-encode");
    assert_eq!(&again[..m], &input[..], "canonical form must match the signing input");
    let sig_back = sign::hex_decode::<64>(decoded.signature).expect("hex");
    assert!(sign::verify(&public, &input, &sig_back));
}

#[test]
fn signing_input_is_stable_for_the_same_document() {
    let id = CString::new("android-test-01").unwrap();
    let doc = sample_doc(&id);
    assert_eq!(signing_input(&doc, 4096).unwrap(), signing_input(&doc, 4096).unwrap());
}

#[test]
fn errors_are_reported_not_panicked() {
    let id = CString::new("android-test-01").unwrap();
    let doc = sample_doc(&id);

    // Small buffer.
    assert_eq!(signing_input(&doc, 8), Err(PYXIS_UTP_ERR_BUFFER_FULL));

    // Null device id.
    let mut no_id = sample_doc(&id);
    no_id.device_id = std::ptr::null();
    assert_eq!(signing_input(&no_id, 4096), Err(PYXIS_UTP_ERR_NULL));

    // Unknown device type.
    let mut bad_type = sample_doc(&id);
    bad_type.device_type = 9;
    assert_eq!(signing_input(&bad_type, 4096), Err(PYXIS_UTP_ERR_INVALID));

    // Non-finite latitude.
    let mut nan = sample_doc(&id);
    nan.lat = f64::NAN;
    assert_eq!(signing_input(&nan, 4096), Err(PYXIS_UTP_ERR_INVALID));

    // Device id with a character outside the allowed set.
    let bad_id = CString::new("android test").unwrap();
    assert_eq!(
        signing_input(&sample_doc(&bad_id), 4096),
        Err(PYXIS_UTP_ERR_INVALID)
    );

    // A signature that is not 128 hex characters.
    let mut out = vec![0u8; 4096];
    let not_hex = [b'z'; 128];
    let n = unsafe {
        pyxis_utp_encode_signed(&doc, not_hex.as_ptr(), out.as_mut_ptr(), out.len())
    };
    assert_eq!(n, PYXIS_UTP_ERR_INVALID);
}

#[test]
fn ed25519_functions_match_the_sign_module() {
    use pyxis_core::ffi::{pyxis_ed25519_public_key, pyxis_ed25519_sign, pyxis_ed25519_verify};

    let seed = [42u8; sign::SECRET_KEY_LEN];
    let msg = b"pyxis device payload";

    let mut public = [0u8; 32];
    assert_eq!(unsafe { pyxis_ed25519_public_key(seed.as_ptr(), public.as_mut_ptr()) }, 0);
    assert_eq!(public, sign::public_key(&seed));

    let mut sig = [0u8; 64];
    assert_eq!(
        unsafe { pyxis_ed25519_sign(seed.as_ptr(), msg.as_ptr(), msg.len(), sig.as_mut_ptr()) },
        0
    );
    assert_eq!(sig, sign::sign(&seed, msg));

    let ok = unsafe { pyxis_ed25519_verify(public.as_ptr(), msg.as_ptr(), msg.len(), sig.as_ptr()) };
    assert_eq!(ok, 1);

    let other = b"pyxis device payloaD";
    let bad = unsafe { pyxis_ed25519_verify(public.as_ptr(), other.as_ptr(), other.len(), sig.as_ptr()) };
    assert_eq!(bad, 0);

    assert_eq!(unsafe { pyxis_ed25519_public_key(std::ptr::null(), public.as_mut_ptr()) }, PYXIS_UTP_ERR_NULL);
    assert_eq!(
        unsafe { pyxis_ed25519_sign(seed.as_ptr(), std::ptr::null(), 0, sig.as_mut_ptr()) },
        PYXIS_UTP_ERR_NULL
    );
}
