// Copyright (c) 2026 TPT Solutions
// SPDX-License-Identifier: MIT OR Apache-2.0
//! Android static library for the pyxis C ABI. Re-exports `pyxis_core::ffi` so that the
//! `#[no_mangle]` functions in `mobile/include/pyxis.h` are linked into the final `.so`.

#![allow(unused_imports)]

pub use pyxis_core::ffi::*;
