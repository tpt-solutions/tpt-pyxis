// Copyright (c) 2026 TPT Solutions
// SPDX-License-Identifier: MIT OR Apache-2.0
//! TLS server configuration for the ingest listener.
//!
//! The loader lives in `pyxis-broker::tls`, shared with the broker's TCP front end. See that
//! module for the provider, the protocol versions and the key types accepted.
//!
//! **Not audited.** See `docs/security-review.md` (S2) before relying on this against an active
//! attacker.

pub use pyxis_broker::tls::load_server_config;
