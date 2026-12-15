// Copyright (c) 2026 TPT Solutions
// SPDX-License-Identifier: MIT OR Apache-2.0
//! The ingest listener over TLS: handshake with the tpt-crypto provider, HTTP over TLS, and
//! refusal of plaintext clients and RSA keys.

use pyxis_broker::broker::Broker;
use pyxis_broker::log::LogConfig;
use pyxis_core::qf_lra::DEFAULT_LIMITS;
use pyxis_ingest::pipeline::Pipeline;
use pyxis_ingest::registry::Registry;
use pyxis_ingest::server::{self, ServerConfig};
use pyxis_ingest::tls::load_server_config;
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, ServerName};
use rustls::{ClientConfig, ClientConnection, RootCertStore, StreamOwned};
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::Arc;

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

/// Start the listener over TLS, with the P-256 test certificate.
fn start_tls(tag: &str) -> SocketAddr {
    let tls = load_server_config(&fixture("leaf_p256.pem"), &fixture("leaf_p256.key"))
        .expect("TLS config");
    let registry = Registry::parse("").unwrap();
    let dir = std::env::temp_dir().join(format!("pyxis-tls-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let broker = Arc::new(Broker::open(&dir, LogConfig::default()).unwrap());
    let pipeline = Arc::new(Pipeline::new(registry, DEFAULT_LIMITS, broker, 100));
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    server::spawn_with(listener, pipeline, ServerConfig::default(), Some(tls)).unwrap();
    addr
}

/// A client that trusts the test CA and uses the tpt-crypto provider.
fn client_config() -> Arc<ClientConfig> {
    let mut roots = RootCertStore::empty();
    for ca in CertificateDer::pem_file_iter(fixture("ca_p256.pem")).unwrap() {
        roots.add(ca.unwrap()).unwrap();
    }
    let config = ClientConfig::builder_with_provider(Arc::new(tpt_crypto_rustls::provider()))
        .with_protocol_versions(&[&rustls::version::TLS13, &rustls::version::TLS12])
        .unwrap()
        .with_root_certificates(roots)
        .with_no_client_auth();
    Arc::new(config)
}

#[test]
fn healthz_is_served_over_tls_1_3() {
    let addr = start_tls("h13");
    let name = ServerName::try_from("localhost").unwrap();
    let conn = ClientConnection::new(client_config(), name).unwrap();
    let mut tls = StreamOwned::new(conn, TcpStream::connect(addr).unwrap());
    tls.write_all(b"GET /healthz HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
        .unwrap();
    let mut response = String::new();
    tls.read_to_string(&mut response).unwrap();
    assert!(response.starts_with("HTTP/1.1 200"), "{response}");
    assert!(response.ends_with("ok\n"), "{response}");
    assert!(
        response.contains("Strict-Transport-Security: max-age=31536000\r\n"),
        "{response}"
    );
    assert_eq!(
        tls.conn.protocol_version(),
        Some(rustls::ProtocolVersion::TLSv1_3)
    );
}

#[test]
fn plaintext_client_gets_no_http_response() {
    let addr = start_tls("plain");
    let mut s = TcpStream::connect(addr).unwrap();
    s.set_read_timeout(Some(std::time::Duration::from_secs(5)))
        .unwrap();
    s.write_all(b"GET /healthz HTTP/1.1\r\nHost: localhost\r\n\r\n")
        .unwrap();
    let mut response = Vec::new();
    let _ = s.read_to_end(&mut response);
    assert!(
        !String::from_utf8_lossy(&response).contains("200"),
        "a plaintext request must not reach the HTTP layer"
    );
}

#[test]
fn rsa_key_is_refused_at_load_time() {
    let err = load_server_config(&fixture("leaf_rsa.pem"), &fixture("leaf_rsa.key"))
        .expect_err("RSA key must be refused");
    assert!(err.contains("RSA"), "{err}");
}

#[test]
fn mismatched_certificate_and_key_are_refused() {
    // P-256 certificate with the RSA key: the pair does not match.
    let err = load_server_config(&fixture("leaf_p256.pem"), &fixture("leaf_rsa.key"))
        .expect_err("mismatched pair must be refused");
    assert!(!err.is_empty());
}

/// The WebSocket path works over TLS: upgrade, send one masked text frame, read the verdict.
#[test]
fn websocket_upgrade_and_verdict_over_tls() {
    let addr = start_tls("ws");
    let name = ServerName::try_from("localhost").unwrap();
    let conn = ClientConnection::new(client_config(), name).unwrap();
    let mut tls = StreamOwned::new(conn, TcpStream::connect(addr).unwrap());

    tls.write_all(
        b"GET /ingest HTTP/1.1\r\nHost: localhost\r\nUpgrade: websocket\r\n\
          Connection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\
          Sec-WebSocket-Version: 13\r\n\r\n",
    )
    .unwrap();
    // Read the 101 response head byte by byte, so nothing past it is consumed.
    let mut head = Vec::new();
    while !head.ends_with(b"\r\n\r\n") {
        let mut b = [0u8; 1];
        tls.read_exact(&mut b).unwrap();
        head.push(b[0]);
    }
    let head = String::from_utf8_lossy(&head);
    assert!(head.starts_with("HTTP/1.1 101"), "{head}");

    // One masked text frame with a payload that is not UTP JSON: expect a MALFORMED verdict.
    let payload = b"not json";
    let mask = [1u8, 2, 3, 4];
    let mut frame = vec![0x81, 0x80 | payload.len() as u8];
    frame.extend_from_slice(&mask);
    frame.extend(payload.iter().enumerate().map(|(i, b)| b ^ mask[i % 4]));
    tls.write_all(&frame).unwrap();

    // Server frame: FIN+text, unmasked, short length.
    let mut hdr = [0u8; 2];
    tls.read_exact(&mut hdr).unwrap();
    assert_eq!(hdr[0], 0x81);
    let mut body = vec![0u8; hdr[1] as usize];
    tls.read_exact(&mut body).unwrap();
    let text = String::from_utf8(body).unwrap();
    assert_eq!(text, r#"{"status":"rejected","reason":"MALFORMED"}"#);
}
