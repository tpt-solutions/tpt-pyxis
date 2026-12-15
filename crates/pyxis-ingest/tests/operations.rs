// Copyright (c) 2026 TPT Solutions
// SPDX-License-Identifier: MIT OR Apache-2.0
//! Operations: health and metrics routes, key revocation, and key rotation, over real sockets.

use pyxis_broker::broker::Broker;
use pyxis_broker::log::LogConfig;
use pyxis_core::qf_lra::DEFAULT_LIMITS;
use pyxis_core::sign::{hex_encode, public_key, sign, SIGNATURE_LEN};
use pyxis_core::utp::{self, DeviceType, Kinematics, Position, Utp, Validation, MAX_INPUT_LEN};
use pyxis_ingest::pipeline::Pipeline;
use pyxis_ingest::registry::Registry;
use pyxis_ingest::server::{self, ServerConfig};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use std::time::Duration;

const OLD: [u8; 32] = [31; 32];
const NEW: [u8; 32] = [32; 32];
const DEV: &str = "dev-ops";
const KEY: &str = "dGhlIHNhbXBsZSBub25jZQ==";

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn signed(secret: &[u8; 32], ts: i64) -> String {
    let base = Utp {
        device_id: DEV,
        device_type: DeviceType::Esp32Tracker,
        timestamp_utc: ts,
        position: Position {
            lat: -36.85,
            lon: 174.76,
            alt_m: 5.0,
            hdop: 1.0,
        },
        kinematics: Kinematics {
            speed_ms: 0.0,
            heading_deg: 0.0,
            accel_ms2: 0.0,
        },
        validation: Validation {
            qf_lra_passed: true,
            spoofing_risk_score: 0.0,
        },
        signature: "",
    };
    let mut buf = [0u8; MAX_INPUT_LEN];
    let n = utp::encode(&base, false, &mut buf).unwrap();
    let sig: [u8; SIGNATURE_LEN] = sign(secret, &buf[..n]);
    let mut h = [0u8; 128];
    hex_encode(&sig, &mut h).unwrap();
    let s = Utp {
        signature: std::str::from_utf8(&h).unwrap(),
        ..base
    };
    let n = utp::encode(&s, true, &mut buf).unwrap();
    String::from_utf8(buf[..n].to_vec()).unwrap()
}

fn start(registry_text: &str, tag: &str) -> std::net::SocketAddr {
    let registry = Registry::parse(registry_text).unwrap();
    let dir = std::env::temp_dir().join(format!("pyxis-ops-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let broker = Arc::new(Broker::open(&dir, LogConfig::default()).unwrap());
    let pipeline = Arc::new(Pipeline::new(registry, DEFAULT_LIMITS, broker, 100));
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    server::spawn(listener, pipeline, ServerConfig::default()).unwrap();
    addr
}

/// One HTTP exchange; the server closes the connection after the response.
fn http_get(addr: std::net::SocketAddr, path: &str) -> String {
    let mut s = TcpStream::connect(addr).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    s.write_all(format!("GET {path} HTTP/1.1\r\nHost: x\r\n\r\n").as_bytes())
        .unwrap();
    let mut out = String::new();
    s.read_to_string(&mut out).unwrap();
    out
}

/// Open a WebSocket and send one text message; return the reply text.
fn send_over_ws(addr: std::net::SocketAddr, text: &str) -> String {
    let mut s = TcpStream::connect(addr).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let req = format!(
        "GET /ingest HTTP/1.1\r\nHost: x\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Version: 13\r\nSec-WebSocket-Key: {KEY}\r\n\r\n"
    );
    s.write_all(req.as_bytes()).unwrap();
    let mut head = Vec::new();
    let mut b = [0u8; 1];
    while !head.ends_with(b"\r\n\r\n") {
        s.read_exact(&mut b).unwrap();
        head.push(b[0]);
    }
    assert!(String::from_utf8_lossy(&head).starts_with("HTTP/1.1 101"));
    let key = [7u8, 8, 9, 10];
    let bytes = text.as_bytes();
    let mut frame = vec![0x81];
    if bytes.len() < 126 {
        frame.push(0x80 | bytes.len() as u8);
    } else {
        frame.push(0x80 | 126);
        frame.extend_from_slice(&(bytes.len() as u16).to_be_bytes());
    }
    frame.extend_from_slice(&key);
    frame.extend(bytes.iter().enumerate().map(|(i, c)| c ^ key[i % 4]));
    s.write_all(&frame).unwrap();
    let mut h = [0u8; 2];
    s.read_exact(&mut h).unwrap();
    let len = if h[1] & 0x7F == 126 {
        let mut l = [0u8; 2];
        s.read_exact(&mut l).unwrap();
        u16::from_be_bytes(l) as usize
    } else {
        (h[1] & 0x7F) as usize
    };
    let mut body = vec![0u8; len];
    s.read_exact(&mut body).unwrap();
    String::from_utf8(body).unwrap()
}

#[test]
fn healthz_and_metrics_respond_and_count_verdicts() {
    let registry = format!("{DEV} {}", hex(&public_key(&OLD)));
    let addr = start(&registry, "metrics");
    assert!(http_get(addr, "/healthz").ends_with("ok\n"));

    let reply = send_over_ws(addr, &signed(&OLD, 1_000));
    assert!(reply.contains("accepted"), "{reply}");
    let reply = send_over_ws(addr, &signed(&OLD, 1_000));
    assert!(reply.contains("DUPLICATE"), "{reply}");

    let metrics = http_get(addr, "/metrics");
    assert!(
        metrics.contains("pyxis_messages_total{result=\"accepted\",code=\"ACCEPTED\"} 1"),
        "{metrics}"
    );
    assert!(
        metrics.contains("pyxis_messages_total{result=\"rejected\",code=\"DUPLICATE\"} 1"),
        "{metrics}"
    );
}

#[test]
fn revoked_key_is_reported_as_revoked_not_as_bad_signature() {
    let registry = format!("{DEV} {} revoked", hex(&public_key(&OLD)));
    let addr = start(&registry, "revoked");
    let reply = send_over_ws(addr, &signed(&OLD, 1_000));
    assert_eq!(reply, "{\"status\":\"rejected\",\"reason\":\"REVOKED\"}");
}

#[test]
fn rotation_accepts_new_key_and_rejects_retired_key() {
    // Old key revoked, new key active.
    let registry = format!(
        "{DEV} {} revoked\n{DEV} {}",
        hex(&public_key(&OLD)),
        hex(&public_key(&NEW))
    );
    let addr = start(&registry, "rotate");
    assert_eq!(
        send_over_ws(addr, &signed(&OLD, 1_000)),
        "{\"status\":\"rejected\",\"reason\":\"REVOKED\"}"
    );
    assert!(send_over_ws(addr, &signed(&NEW, 1_000)).contains("accepted"));
}

#[test]
fn unknown_path_without_upgrade_is_refused() {
    let registry = format!("{DEV} {}", hex(&public_key(&OLD)));
    let addr = start(&registry, "nopath");
    assert!(http_get(addr, "/nope").starts_with("HTTP/1.1 400"));
}

#[test]
fn one_address_cannot_hold_every_connection() {
    // Idle WebSockets from loopback fill the per-address limit; the next one is refused with 503.
    let registry = format!("{DEV} {}", hex(&public_key(&OLD)));
    let reg = Registry::parse(&registry).unwrap();
    let dir = std::env::temp_dir().join(format!("pyxis-ops-peraddr-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let broker = Arc::new(Broker::open(&dir, LogConfig::default()).unwrap());
    let pipeline = Arc::new(Pipeline::new(reg, DEFAULT_LIMITS, broker, 100));
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let cfg = ServerConfig {
        max_per_address: 2,
        ..ServerConfig::default()
    };
    server::spawn(listener, Arc::clone(&pipeline), cfg).unwrap();

    let mut held = Vec::new();
    for _ in 0..2 {
        let mut s = TcpStream::connect(addr).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        s.write_all(format!("GET /ingest HTTP/1.1\r\nHost: x\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Version: 13\r\nSec-WebSocket-Key: {KEY}\r\n\r\n").as_bytes()).unwrap();
        let mut b = [0u8; 12];
        s.read_exact(&mut b).unwrap();
        assert_eq!(&b, b"HTTP/1.1 101");
        held.push(s);
    }
    let third = http_get(addr, "/healthz");
    assert!(third.starts_with("HTTP/1.1 503"), "{third}");
    assert_eq!(
        pipeline
            .metrics()
            .connections_refused
            .load(std::sync::atomic::Ordering::SeqCst),
        1
    );
    drop(held);
}
