// Copyright (c) 2026 TPT Solutions
// SPDX-License-Identifier: MIT OR Apache-2.0
//! `pyxis-ingest`: accepts signed UTP payloads over WebSocket, validates them,
//! and publishes accepted payloads to `telemetry.validated`.
//!
//! Modules: [`sha1`] and [`base64`] (handshake primitives), [`ws`] (RFC 6455),
//! [`registry`] (enrolled device keys), [`pipeline`] (validation), [`server`]
//! (connections and limits).
//!
//! Dependencies: `pyxis-core` (with `sign`), `pyxis-broker`, and for TLS `rustls` (no default
//! features, so no C crypto) with `tpt-crypto-rustls`.

#![forbid(unsafe_code)]

pub mod base64;
pub mod metrics;
pub mod pipeline;
pub mod registry;
pub mod server;
pub mod sha1;
pub mod tls;
pub mod ws;
