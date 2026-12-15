// Copyright (c) 2026 TPT Solutions
// SPDX-License-Identifier: MIT OR Apache-2.0
//! End-to-end: WebSocket handshake, signed UTP ingest, rejection paths, and publish to the broker.

use pyxis_broker::broker::Broker;
use pyxis_broker::log::LogConfig;
use pyxis_core::qf_lra::DEFAULT_LIMITS;
use pyxis_core::sign::{hex_encode, public_key, sign, SIGNATURE_LEN};
use pyxis_core::utp::{self, DeviceType, Kinematics, Position, Utp, Validation, MAX_INPUT_LEN};
use pyxis_ingest::pipeline::{Pipeline, TOPIC_VALIDATED};
use pyxis_ingest::registry::Registry;
use pyxis_ingest::server::{self, ServerConfig};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use std::time::Duration;

const SECRET: [u8; 32] = [11; 32];
const DEV: &str = "esp32-0042";

fn temp_broker_dir(tag: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(std::format!("pyxis-e2e-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    d
}

fn signed(ts: i64, lat: f64, lon: f64) -> std::string::String {
    let base = Utp {
        device_id: DEV,
        device_type: DeviceType::Esp32Tracker,
        timestamp_utc: ts,
        position: Position {
            lat,
            lon,
            alt_m: 30.0,
            hdop: 1.1,
        },
        kinematics: Kinematics {
            speed_ms: 0.0,
            heading_deg: 0.0,
            accel_ms2: 0.0,
        },
        validation: Validation {
            qf_lra_passed: true,
            spoofing_risk_score: 0.01,
        },
        signature: "",
    };
    let mut buf = [0u8; MAX_INPUT_LEN];
    let n = utp::encode(&base, false, &mut buf).unwrap();
    let sig: [u8; SIGNATURE_LEN] = sign(&SECRET, &buf[..n]);
    let mut hex = [0u8; 128];
    hex_encode(&sig, &mut hex).unwrap();
    let signed = Utp {
        signature: std::str::from_utf8(&hex).unwrap(),
        ..base
    };
    let n = utp::encode(&signed, true, &mut buf).unwrap();
    std::string::String::from_utf8(buf[..n].to_vec()).unwrap()
}

struct Ws {
    s: TcpStream,
}

impl Ws {
    fn connect(addr: std::net::SocketAddr, key: &str) -> (Ws, std::string::String) {
        let mut s = TcpStream::connect(addr).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let req = std::format!(
            "GET /ingest HTTP/1.1\r\nHost: localhost\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Version: 13\r\nSec-WebSocket-Key: {key}\r\n\r\n"
        );
        s.write_all(req.as_bytes()).unwrap();
        let mut head = Vec::new();
        let mut b = [0u8; 1];
        while !head.ends_with(b"\r\n\r\n") {
            s.read_exact(&mut b).unwrap();
            head.push(b[0]);
        }
        (Ws { s }, std::string::String::from_utf8(head).unwrap())
    }

    /// Masked client frame, as the RFC requires.
    fn send(&mut self, opcode: u8, payload: &[u8]) {
        let key = [0x12u8, 0x34, 0x56, 0x78];
        let mut out = vec![0x80 | opcode];
        let len = payload.len();
        if len < 126 {
            out.push(0x80 | len as u8);
        } else {
            out.push(0x80 | 126);
            out.extend_from_slice(&(len as u16).to_be_bytes());
        }
        out.extend_from_slice(&key);
        out.extend(payload.iter().enumerate().map(|(i, b)| b ^ key[i % 4]));
        self.s.write_all(&out).unwrap();
    }

    /// Unmasked raw frame, for protocol-violation tests.
    fn send_raw(&mut self, bytes: &[u8]) {
        self.s.write_all(bytes).unwrap();
    }

    fn recv(&mut self) -> (u8, Vec<u8>) {
        let mut h = [0u8; 2];
        self.s.read_exact(&mut h).unwrap();
        let len = match h[1] & 0x7F {
            126 => {
                let mut b = [0u8; 2];
                self.s.read_exact(&mut b).unwrap();
                u16::from_be_bytes(b) as usize
            }
            n => n as usize,
        };
        let mut payload = vec![0u8; len];
        self.s.read_exact(&mut payload).unwrap();
        (h[0] & 0x0F, payload)
    }
}

fn start(tag: &str) -> (std::net::SocketAddr, Arc<Broker>) {
    let reg_hex: std::string::String = public_key(&SECRET)
        .iter()
        .map(|b| std::format!("{b:02x}"))
        .collect();
    let registry = Registry::parse(&std::format!("{DEV} {reg_hex}")).unwrap();
    let broker = Arc::new(Broker::open(&temp_broker_dir(tag), LogConfig::default()).unwrap());
    let pipeline = Arc::new(Pipeline::new(
        registry,
        DEFAULT_LIMITS,
        Arc::clone(&broker),
        1000,
    ));
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    server::spawn(listener, pipeline, ServerConfig::default()).unwrap();
    (addr, broker)
}

const KEY: &str = "dGhlIHNhbXBsZSBub25jZQ==";

#[test]
fn valid_signed_payload_is_accepted_and_published() {
    let (addr, broker) = start("ok");
    let (mut ws, head) = Ws::connect(addr, KEY);
    assert!(head.starts_with("HTTP/1.1 101"), "{head}");
    assert!(head.contains("Sec-WebSocket-Accept: s3pPLMBiTxaQ9kYGzzhZRbK+xOo="));

    let msg = signed(1_700_000_000_000, -36.8485, 174.7633);
    ws.send(0x1, msg.as_bytes());
    let (op, body) = ws.recv();
    assert_eq!(op, 0x1);
    assert_eq!(
        std::string::String::from_utf8(body).unwrap(),
        "{\"status\":\"accepted\",\"offset\":0}"
    );

    let stored = broker.read(TOPIC_VALIDATED, 0, 10).unwrap();
    assert_eq!(stored.len(), 1);
    assert_eq!(stored[0].payload.as_ref(), msg.as_bytes());
}

#[test]
fn tampered_duplicate_and_teleport_are_rejected_with_codes() {
    let (addr, _broker) = start("rej");
    let (mut ws, _) = Ws::connect(addr, KEY);

    let good = signed(1_700_000_000_000, -36.8485, 174.7633);
    let tampered = good.replace("\"lat\":-36.8485000", "\"lat\":-36.8000000");
    ws.send(0x1, tampered.as_bytes());
    assert_eq!(
        std::string::String::from_utf8(ws.recv().1).unwrap(),
        "{\"status\":\"rejected\",\"reason\":\"BAD_SIGNATURE\"}"
    );

    ws.send(0x1, good.as_bytes());
    assert!(std::string::String::from_utf8(ws.recv().1)
        .unwrap()
        .contains("accepted"));

    ws.send(0x1, good.as_bytes());
    assert_eq!(
        std::string::String::from_utf8(ws.recv().1).unwrap(),
        "{\"status\":\"rejected\",\"reason\":\"DUPLICATE\"}"
    );

    let far = signed(1_700_000_001_000, -36.8485, 174.9000);
    ws.send(0x1, far.as_bytes());
    assert_eq!(
        std::string::String::from_utf8(ws.recv().1).unwrap(),
        "{\"status\":\"rejected\",\"reason\":\"IMPLIED_SPEED\"}"
    );
}

#[test]
fn ping_is_answered_with_pong() {
    let (addr, _broker) = start("ping");
    let (mut ws, _) = Ws::connect(addr, KEY);
    ws.send(0x9, b"hb");
    assert_eq!(ws.recv(), (0xA, b"hb".to_vec()));
}

#[test]
fn unmasked_client_frame_closes_with_1002() {
    let (addr, _broker) = start("unmasked");
    let (mut ws, _) = Ws::connect(addr, KEY);
    ws.send_raw(&[0x81, 0x02, b'h', b'i']);
    let (op, body) = ws.recv();
    assert_eq!(op, 0x8);
    assert_eq!(u16::from_be_bytes([body[0], body[1]]), 1002);
}

#[test]
fn bad_handshake_gets_400_and_no_upgrade() {
    let (addr, _broker) = start("badhs");
    let mut s = TcpStream::connect(addr).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    s.write_all(b"GET / HTTP/1.1\r\nHost: x\r\n\r\n").unwrap();
    let mut out = std::string::String::new();
    s.read_to_string(&mut out).unwrap();
    assert!(out.starts_with("HTTP/1.1 400"), "{out}");
}

#[test]
fn unknown_device_and_malformed_json_are_reported() {
    let (addr, _broker) = start("unknown");
    let (mut ws, _) = Ws::connect(addr, KEY);
    ws.send(0x1, b"{\"device_id\":\"nobody\"}");
    assert_eq!(
        std::string::String::from_utf8(ws.recv().1).unwrap(),
        "{\"status\":\"rejected\",\"reason\":\"MALFORMED\"}"
    );
}
