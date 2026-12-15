// Copyright (c) 2026 TPT Solutions
// SPDX-License-Identifier: MIT OR Apache-2.0
//! Loopback load generator for the ingest service.
//!
//! Starts an ingest server in-process (broker in a temp directory), then runs N
//! simulated devices. Each device opens one WebSocket and sends signed UTP
//! payloads one at a time, waiting for each reply. Reports throughput and
//! latency percentiles.
//!
//! This measures one host over loopback. It excludes network RTT, TLS, and
//! fleet-scale contention. Read docs/performance.md before quoting numbers.
//!
//! ```text
//! cargo run --release -p pyxis-ingest --example loadgen -- --clients 16 --messages 2000
//! ```

use pyxis_broker::broker::Broker;
use pyxis_broker::log::{FsyncPolicy, LogConfig, Retention};
use pyxis_core::qf_lra::DEFAULT_LIMITS;
use pyxis_core::sign::{hex_encode, public_key, sign, SIGNATURE_LEN};
use pyxis_core::utp::{self, DeviceType, Kinematics, Position, Utp, Validation, MAX_INPUT_LEN};
use pyxis_ingest::pipeline::Pipeline;
use pyxis_ingest::registry::Registry;
use pyxis_ingest::server::{self, ServerConfig};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use std::time::{Duration, Instant};

struct Args {
    clients: usize,
    messages: usize,
    fsync: FsyncPolicy,
}

fn parse_args() -> Args {
    let mut a = Args {
        clients: 8,
        messages: 1000,
        fsync: FsyncPolicy::Always,
    };
    let mut it = std::env::args().skip(1);
    while let Some(flag) = it.next() {
        let v = it.next().unwrap_or_default();
        match flag.as_str() {
            "--clients" => a.clients = v.parse().expect("--clients N"),
            "--messages" => a.messages = v.parse().expect("--messages N"),
            "--fsync" => {
                a.fsync = match v.as_str() {
                    "always" => FsyncPolicy::Always,
                    "never" => FsyncPolicy::Never,
                    _ => panic!("--fsync always|never"),
                }
            }
            other => panic!("unknown flag {other}"),
        }
    }
    a
}

fn device_secret(i: usize) -> [u8; 32] {
    let mut s = [0u8; 32];
    s[0] = (i & 0xFF) as u8;
    s[1] = (i >> 8) as u8;
    s[2..].fill(0x5A);
    s
}

fn device_id(i: usize) -> std::string::String {
    std::format!("load-{i:04}")
}

/// Build a signed UTP payload for device `i` at time `ts` and position index `k`.
fn payload(i: usize, ts: i64, k: usize) -> std::string::String {
    // A slow walk, so the transition checks pass: about 1.4 m/s eastwards.
    let lon = 174.7633 + k as f64 * 1.4 / 90_000.0;
    let base = Utp {
        device_id: "",
        device_type: DeviceType::MobileAndroid,
        timestamp_utc: ts,
        position: Position {
            lat: -36.8485,
            lon,
            alt_m: 12.0,
            hdop: 0.9,
        },
        kinematics: Kinematics {
            speed_ms: 1.4,
            heading_deg: 90.0,
            accel_ms2: 0.0,
        },
        validation: Validation {
            qf_lra_passed: true,
            spoofing_risk_score: 0.0,
        },
        signature: "",
    };
    let id = device_id(i);
    let base = Utp {
        device_id: &id,
        ..base
    };
    let mut buf = [0u8; MAX_INPUT_LEN];
    let n = utp::encode(&base, false, &mut buf).unwrap();
    let sig: [u8; SIGNATURE_LEN] = sign(&device_secret(i), &buf[..n]);
    let mut hex = [0u8; 128];
    hex_encode(&sig, &mut hex).unwrap();
    let signed = Utp {
        signature: std::str::from_utf8(&hex).unwrap(),
        ..base
    };
    let n = utp::encode(&signed, true, &mut buf).unwrap();
    std::string::String::from_utf8(buf[..n].to_vec()).unwrap()
}

/// Client side of the WebSocket: masked text frames out, unmasked frames in.
struct Ws(TcpStream);

impl Ws {
    fn connect(addr: std::net::SocketAddr) -> Ws {
        let mut s = TcpStream::connect(addr).unwrap();
        s.set_nodelay(true).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        let req = "GET /ingest HTTP/1.1\r\nHost: localhost\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Version: 13\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\r\n";
        s.write_all(req.as_bytes()).unwrap();
        let mut head = Vec::new();
        let mut b = [0u8; 1];
        while !head.ends_with(b"\r\n\r\n") {
            s.read_exact(&mut b).unwrap();
            head.push(b[0]);
        }
        assert!(head.starts_with(b"HTTP/1.1 101"), "handshake failed");
        Ws(s)
    }

    fn send_text(&mut self, text: &[u8], key: [u8; 4], frame: &mut Vec<u8>) {
        frame.clear();
        frame.push(0x81);
        let len = text.len();
        if len < 126 {
            frame.push(0x80 | len as u8);
        } else {
            frame.push(0x80 | 126);
            frame.extend_from_slice(&(len as u16).to_be_bytes());
        }
        frame.extend_from_slice(&key);
        frame.extend(text.iter().enumerate().map(|(i, b)| b ^ key[i % 4]));
        self.0.write_all(frame).unwrap();
    }

    fn recv_text(&mut self) -> std::string::String {
        let mut h = [0u8; 2];
        self.0.read_exact(&mut h).unwrap();
        let len = match h[1] & 0x7F {
            126 => {
                let mut b = [0u8; 2];
                self.0.read_exact(&mut b).unwrap();
                u16::from_be_bytes(b) as usize
            }
            n => n as usize,
        };
        let mut body = vec![0u8; len];
        self.0.read_exact(&mut body).unwrap();
        std::string::String::from_utf8(body).unwrap()
    }
}

fn percentile(sorted: &[u128], p: f64) -> u128 {
    if sorted.is_empty() {
        return 0;
    }
    let idx = ((sorted.len() as f64 - 1.0) * p).round() as usize;
    sorted[idx]
}

fn main() {
    let args = parse_args();
    let mut entries = std::string::String::new();
    for i in 0..args.clients {
        let hex: std::string::String = public_key(&device_secret(i))
            .iter()
            .map(|b| std::format!("{b:02x}"))
            .collect();
        entries.push_str(&std::format!("{} {hex}\n", device_id(i)));
    }
    let registry = Registry::parse(&entries).unwrap();

    let dir = std::env::temp_dir().join(std::format!("pyxis-loadgen-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let log_cfg = LogConfig {
        fsync: args.fsync,
        retention: Retention::KeepAll,
        ..LogConfig::default()
    };
    let broker = Arc::new(Broker::open(&dir, log_cfg).unwrap());
    let pipeline = Arc::new(Pipeline::new(
        registry,
        DEFAULT_LIMITS,
        Arc::clone(&broker),
        10_000_000,
    ));
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let cfg = ServerConfig {
        max_connections: args.clients + 8,
        // Every client connects from loopback, so the per-address limit must allow them all.
        max_per_address: args.clients + 8,
        ..ServerConfig::default()
    };
    server::spawn(listener, pipeline, cfg).unwrap();

    println!(
        "loadgen: {} clients x {} messages, fsync={:?}, loopback {addr}",
        args.clients, args.messages, args.fsync
    );
    let start = Instant::now();
    let handles: Vec<_> = (0..args.clients)
        .map(|i| {
            let messages = args.messages;
            std::thread::spawn(move || {
                let mut ws = Ws::connect(addr);
                let mut lat = Vec::with_capacity(messages);
                let mut frame = Vec::with_capacity(1024);
                let mut accepted = 0usize;
                for k in 0..messages {
                    let text = payload(i, 1_700_000_000_000 + k as i64 * 1000, k);
                    let key = [(k & 0xFF) as u8, 0x21, 0x37, (i & 0xFF) as u8];
                    let t0 = Instant::now();
                    ws.send_text(text.as_bytes(), key, &mut frame);
                    let reply = ws.recv_text();
                    lat.push(t0.elapsed().as_micros());
                    if reply.contains("\"accepted\"") {
                        accepted += 1;
                    }
                }
                (lat, accepted)
            })
        })
        .collect();

    let mut all = Vec::new();
    let mut accepted = 0usize;
    for h in handles {
        let (lat, acc) = h.join().unwrap();
        all.extend(lat);
        accepted += acc;
    }
    let elapsed = start.elapsed();
    all.sort_unstable();
    let total = all.len();
    let secs = elapsed.as_secs_f64();
    println!(
        "sent {total}, accepted {accepted}, rejected {}",
        total - accepted
    );
    println!(
        "elapsed {secs:.2} s, throughput {:.0} msg/s",
        total as f64 / secs
    );
    println!(
        "latency (round trip, us): p50 {}  p95 {}  p99 {}  max {}",
        percentile(&all, 0.50),
        percentile(&all, 0.95),
        percentile(&all, 0.99),
        all.last().copied().unwrap_or(0)
    );
    let _ = std::fs::remove_dir_all(dir);
}
