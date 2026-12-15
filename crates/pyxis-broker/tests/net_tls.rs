// Copyright (c) 2026 TPT Solutions
// SPDX-License-Identifier: MIT OR Apache-2.0
//! TCP front end over TLS: the same protocol as `net.rs`, wrapped in TLS 1.2/1.3 with the
//! tpt-crypto provider. Fixtures are test-only (see `tests/fixtures/README.md`).

use pyxis_broker::broker::Broker;
use pyxis_broker::log::LogConfig;
use pyxis_broker::net::{spawn_server_with, Client, NetError, ServerConfig};
use pyxis_broker::tls::{load_client_config, load_server_config};
use rustls::pki_types::ServerName;
use rustls::{ClientConfig, RootCertStore};
use std::net::{SocketAddr, TcpListener};
use std::path::{Path, PathBuf};
use std::sync::Arc;

const TOKEN: &[u8] = b"test-token-0123456789";

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join(name)
}

/// Start a TLS server on loopback, using the test certificate for `localhost`.
fn start_tls(tag: &str) -> (SocketAddr, PathBuf) {
    let dir = std::env::temp_dir().join(std::format!("pyxis-nettls-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let broker = Arc::new(Broker::open(&dir, LogConfig::default()).unwrap());
    let tls = load_server_config(&fixture("leaf_p256.pem"), &fixture("leaf_p256.key")).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    spawn_server_with(listener, broker, ServerConfig::default(), TOKEN, Some(tls)).unwrap();
    (addr, dir)
}

fn trusted() -> Arc<ClientConfig> {
    load_client_config(&fixture("ca_p256.pem")).unwrap()
}

fn localhost() -> ServerName<'static> {
    ServerName::try_from("localhost").unwrap()
}

fn connect_tls(addr: SocketAddr) -> Client {
    Client::connect_tls(addr, localhost(), trusted(), TOKEN).unwrap()
}

#[test]
fn publish_fetch_commit_round_trip_over_tls() {
    let (addr, dir) = start_tls("rt");
    let mut c = connect_tls(addr);
    assert_eq!(c.publish("telemetry.validated", b"one").unwrap(), 0);
    assert_eq!(c.publish("telemetry.validated", b"two").unwrap(), 1);
    let got = c.fetch("telemetry.validated", 0, 10).unwrap();
    assert_eq!(got.len(), 2);
    assert_eq!(got[1].payload.as_ref(), b"two");
    c.commit("telemetry.validated", "tpt-transport", 2).unwrap();
    assert_eq!(
        c.committed("telemetry.validated", "tpt-transport").unwrap(),
        Some(2)
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn subscriber_receives_backlog_over_tls() {
    let (addr, dir) = start_tls("sub");
    let mut publisher = connect_tls(addr);
    publisher.publish("telemetry.validated", b"first").unwrap();
    publisher.publish("telemetry.validated", b"second").unwrap();
    let mut sub = connect_tls(addr)
        .subscribe("telemetry.validated", 0)
        .unwrap();
    assert_eq!(sub.next_message().unwrap().payload.as_ref(), b"first");
    assert_eq!(sub.next_message().unwrap().payload.as_ref(), b"second");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn wrong_token_is_refused_over_tls() {
    let (addr, dir) = start_tls("badtok");
    let result = Client::connect_tls(addr, localhost(), trusted(), b"not-the-token-0123456789");
    assert!(matches!(result, Err(NetError::Remote { code: 5, .. })));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn plaintext_client_is_refused_by_tls_server() {
    let (addr, dir) = start_tls("plain");
    // A plain client sends its AUTH frame as the first bytes; the TLS handshake fails and the
    // server closes the socket, so the client never gets an OK.
    let result = Client::connect(addr, TOKEN);
    assert!(result.is_err(), "plaintext client was accepted");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn server_certificate_from_untrusted_ca_is_refused() {
    let (addr, dir) = start_tls("untrusted");
    let empty = ClientConfig::builder_with_provider(Arc::new(tpt_crypto_rustls::provider()))
        .with_protocol_versions(&[&rustls::version::TLS13, &rustls::version::TLS12])
        .unwrap()
        .with_root_certificates(RootCertStore::empty())
        .with_no_client_auth();
    let result = Client::connect_tls(addr, localhost(), Arc::new(empty), TOKEN);
    assert!(matches!(result, Err(NetError::Io(_))));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn server_name_mismatch_is_refused() {
    let (addr, dir) = start_tls("name");
    let other = ServerName::try_from("broker.example.invalid").unwrap();
    let result = Client::connect_tls(addr, other, trusted(), TOKEN);
    assert!(matches!(result, Err(NetError::Io(_))));
    let _ = std::fs::remove_dir_all(dir);
}
