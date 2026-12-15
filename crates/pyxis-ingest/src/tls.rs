// Copyright (c) 2026 TPT Solutions
// SPDX-License-Identifier: MIT OR Apache-2.0
//! TLS server configuration for the ingest listener.
//!
//! Uses the tpt-crypto provider from `tpt-crypto-rustls`. Only TLS 1.2 and TLS 1.3 are
//! offered. The key must be PKCS#8 Ed25519, P-256 or P-384: tpt-crypto cannot sign with
//! RSA, so an RSA key is refused at start-up.
//!
//! **Not audited.** Neither tpt-crypto nor tpt-crypto-rustls has had an external audit.
//! See `docs/security-review.md` (S2) before relying on this against an active attacker.

use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use rustls::version::{TLS12, TLS13};
use rustls::ServerConfig;
use std::path::Path;
use std::sync::Arc;

/// Load a PEM certificate chain and PEM private key into a server config.
pub fn load_server_config(cert: &Path, key: &Path) -> Result<Arc<ServerConfig>, String> {
    let chain = CertificateDer::pem_file_iter(cert)
        .map_err(|e| format!("cannot read certificate {}: {e}", cert.display()))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("invalid certificate PEM in {}: {e}", cert.display()))?;
    if chain.is_empty() {
        return Err(format!("no certificate in {}", cert.display()));
    }
    let key = PrivateKeyDer::from_pem_file(key)
        .map_err(|e| format!("cannot read private key {}: {e}", key.display()))?;

    let provider = Arc::new(tpt_crypto_rustls::provider());
    let config = ServerConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&TLS13, &TLS12])
        .map_err(|e| format!("TLS versions: {e}"))?
        .with_no_client_auth()
        .with_single_cert(chain, key)
        .map_err(|e| format!("certificate and key rejected: {e}"))?;
    Ok(Arc::new(config))
}
