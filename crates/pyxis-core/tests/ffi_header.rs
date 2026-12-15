// Copyright (c) 2026 TPT Solutions
// SPDX-License-Identifier: MIT OR Apache-2.0
//! CI check: `mobile/include/pyxis.h` matches the exported C ABI in `src/ffi.rs`.
//! Compares function names, the ABI version, and the PyxisSample field order and types.
#![cfg(feature = "ffi")]

use pyxis_core::ffi::{pyxis_abi_version, pyxis_check_sample, pyxis_check_transition, PyxisSample, PyxisUtp};
use std::path::PathBuf;

fn read(rel: &str) -> String {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    std::fs::read_to_string(root.join(rel)).unwrap_or_else(|e| panic!("cannot read {rel}: {e}"))
}

/// Names of every `pyxis_<ident>` immediately followed by `(` in `text`.
fn function_names(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(i) = rest.find("pyxis_") {
        let after = &rest[i..];
        let end = after
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .unwrap_or(after.len());
        let name = &after[..end];
        let tail = after[end..].trim_start();
        if tail.starts_with('(') && !name.is_empty() {
            out.push(name.to_string());
        }
        rest = &after[end.max(1)..];
    }
    out.sort();
    out.dedup();
    out
}

/// Exported names declared with `#[no_mangle]` in the Rust source.
fn rust_exports(src: &str) -> Vec<String> {
    let mut out: Vec<String> = src
        .lines()
        .filter(|l| l.contains("extern \"C\" fn pyxis_"))
        .map(|l| {
            let start = l.find("fn pyxis_").unwrap() + 3;
            let rest = &l[start..];
            let end = rest.find('(').unwrap();
            rest[..end].to_string()
        })
        .collect();
    out.sort();
    out
}

fn header_struct_fields(header: &str, struct_name: &str) -> Vec<(String, String)> {
    let start = header.find(&format!("typedef struct {struct_name} {{")).unwrap();
    let body = &header[start..];
    let body = &body[body.find('{').unwrap() + 1..body.find('}').unwrap()];
    body.lines()
        .filter(|l| l.contains(';'))
        .map(|l| {
            let decl = l.split("/*").next().unwrap().trim().trim_end_matches(';');
            let mut it = decl.rsplitn(2, ' ');
            let raw_name = it.next().unwrap();
            let ty = it.next().unwrap().to_string();
            // "const char *device_id": the star belongs to the type, not the name.
            let stars = raw_name.len() - raw_name.trim_start_matches('*').len();
            let name = raw_name.trim_start_matches('*').to_string();
            let ty = if stars > 0 { format!("{ty} {}", "*".repeat(stars)) } else { ty };
            (ty, name)
        })
        .collect()
}

#[test]
fn header_declares_exactly_the_exported_functions() {
    let header = read("mobile/include/pyxis.h");
    let src = read("crates/pyxis-core/src/ffi.rs");
    let mut declared = function_names(&header);
    declared.retain(|n| n != "pyxis_h"); // include guard is not a function
    let mut exported = rust_exports(&src);
    declared.sort();
    exported.sort();
    assert_eq!(declared, exported);
}

#[test]
fn header_struct_matches_rust_layout() {
    let header = read("mobile/include/pyxis.h");
    let fields = header_struct_fields(&header, "PyxisSample");
    let expected = [
        ("int64_t", "timestamp_ms"),
        ("double", "lat"),
        ("double", "lon"),
        ("double", "alt_m"),
        ("double", "speed_ms"),
        ("double", "accel_ms2"),
    ];
    assert_eq!(fields.len(), expected.len());
    for ((ty, name), (ety, ename)) in fields.iter().zip(expected) {
        assert_eq!((ty.as_str(), name.as_str()), (ety, ename));
    }
    assert_eq!(
        std::mem::size_of::<PyxisSample>(),
        8 + 5 * 8,
        "repr(C) layout must match the header"
    );
}

#[test]
fn header_abi_version_matches() {
    let header = read("mobile/include/pyxis.h");
    assert!(header.contains("ABI version 3"));
    assert_eq!(pyxis_abi_version(), 3);
}

#[test]
fn exported_functions_behave_across_the_boundary() {
    let ok = PyxisSample {
        timestamp_ms: 0,
        lat: -36.85,
        lon: 174.76,
        alt_m: 10.0,
        speed_ms: 0.0,
        accel_ms2: 0.0,
    };
    let bad = PyxisSample { lat: 95.0, ..ok };
    unsafe {
        assert_eq!(pyxis_check_sample(&ok), 0);
        assert_eq!(pyxis_check_sample(&bad), 2); // LatRange
        assert_eq!(pyxis_check_sample(std::ptr::null()), -1);
        assert_eq!(pyxis_check_transition(std::ptr::null(), &ok), 0);
        assert_eq!(pyxis_check_transition(&ok, std::ptr::null()), -1);
    }
}

#[test]
fn header_utp_struct_matches_rust_layout() {
    let header = read("mobile/include/pyxis.h");
    let fields = header_struct_fields(&header, "PyxisUtp");
    let expected = [
        ("const char *", "device_id"),
        ("int32_t", "device_type"),
        ("int64_t", "timestamp_utc"),
        ("double", "lat"),
        ("double", "lon"),
        ("double", "alt_m"),
        ("double", "hdop"),
        ("double", "speed_ms"),
        ("double", "heading_deg"),
        ("double", "accel_ms2"),
        ("int32_t", "qf_lra_passed"),
        ("double", "spoofing_risk_score"),
    ];
    assert_eq!(fields.len(), expected.len());
    for ((ty, name), (ety, ename)) in fields.iter().zip(expected) {
        assert_eq!((ty.as_str(), name.as_str()), (ety, ename));
    }
    // Pointer (8) + i32 (4, padded to 8) + i64 (8) + 7 f64 (56) + i32 (4, padded to 8) + f64 (8).
    assert_eq!(std::mem::size_of::<PyxisUtp>(), 96, "repr(C) layout must match the header");
}
