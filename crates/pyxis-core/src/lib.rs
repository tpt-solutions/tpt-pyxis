// Copyright (c) 2026 TPT Solutions
// SPDX-License-Identifier: MIT OR Apache-2.0
//! tpt-pyxis core: parsing, geodesy, sensor fusion, QF_LRA validation and the
//! Unified Telemetry Protocol (UTP) codec.
//!
//! The crate is `no_std` (no allocator needed) so it can run on firmware.
//! Only `libm` is required for trigonometry; signing is behind the `sign`
//! feature and the C ABI behind the `ffi` feature.

#![cfg_attr(not(test), no_std)]
#![deny(unsafe_code)]

pub mod geo;
pub mod kalman;
pub mod nmea;
pub mod qf_lra;
pub mod spoof;
pub mod ubx;
pub mod utp;

#[cfg(feature = "sign")]
pub mod sign;

#[cfg(feature = "ffi")]
pub mod ffi;

/// Crate version, as "major.minor.patch".
pub const VERSION: &str = "0.1.0";
