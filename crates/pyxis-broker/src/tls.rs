// Copyright (c) 2026 TPT Solutions
// SPDX-License-Identifier: MIT OR Apache-2.0
//! TLS configuration helpers for the TCP front end.
//!
//! Uses the tpt-crypto provider from `tpt-crypto-rustls`. Only TLS 1.2 and TLS 1.3 are
//! offered. The server key must be PKCS#8 Ed25519, P-256 or P-384: tpt-crypto cannot sign with
//! RSA, so an RSA key is refused at load time.
//!
//! **Not audited.** Neither tpt-crypto nor tpt-crypto-rustls has had an external audit.
//! See `docs/security-review.md` (S1, S2).

use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use rustls::version::{TLS12, TLS13};
use rustls::{ClientConfig, RootCertStore, ServerConfig};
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

/// Load a client config that trusts the certificates in a PEM file (for example a private CA).
pub fn load_client_config(roots: &Path) -> Result<Arc<ClientConfig>, String> {
    let mut store = RootCertStore::empty();
    for cert in CertificateDer::pem_file_iter(roots)
        .map_err(|e| format!("cannot read CA file {}: {e}", roots.display()))?
    {
        let cert = cert.map_err(|e| format!("invalid CA PEM in {}: {e}", roots.display()))?;
        store
            .add(cert)
            .map_err(|e| format!("unusable CA certificate in {}: {e}", roots.display()))?;
    }
    if store.is_empty() {
        return Err(format!("no CA certificate in {}", roots.display()));
    }
    let provider = Arc::new(tpt_crypto_rustls::provider());
    let config = ClientConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&TLS13, &TLS12])
        .map_err(|e| format!("TLS versions: {e}"))?
        .with_root_certificates(store)
        .with_no_client_auth();
    Ok(Arc::new(config))
}
