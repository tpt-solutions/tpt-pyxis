// Copyright (c) 2026 TPT Solutions
// SPDX-License-Identifier: MIT OR Apache-2.0
//! TCP front end: publish, fetch, commit, and streaming subscription over loopback.

use pyxis_broker::broker::Broker;
use pyxis_broker::log::LogConfig;
use pyxis_broker::net::{spawn_server, Client, NetError, ServerConfig};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::Arc;

const TOKEN: &[u8] = b"test-token-0123456789";

fn start(tag: &str) -> (std::net::SocketAddr, PathBuf) {
    let dir = std::env::temp_dir().join(std::format!("pyxis-net-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let broker = Arc::new(Broker::open(&dir, LogConfig::default()).unwrap());
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    spawn_server(listener, broker, ServerConfig::default(), TOKEN).unwrap();
    (addr, dir)
}

fn connect(addr: std::net::SocketAddr) -> Client {
    Client::connect(addr, TOKEN).unwrap()
}

#[test]
fn publish_fetch_commit_round_trip() {
    let (addr, dir) = start("rt");
    let mut c = connect(addr);
    assert_eq!(c.publish("telemetry.validated", b"one").unwrap(), 0);
    assert_eq!(c.publish("telemetry.validated", b"two").unwrap(), 1);
    let got = c.fetch("telemetry.validated", 0, 10).unwrap();
    assert_eq!(got.len(), 2);
    assert_eq!(got[1].payload.as_ref(), b"two");
    assert_eq!(
        c.committed("telemetry.validated", "tpt-transport").unwrap(),
        None
    );
    c.commit("telemetry.validated", "tpt-transport", 2).unwrap();
    assert_eq!(
        c.committed("telemetry.validated", "tpt-transport").unwrap(),
        Some(2)
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn remote_errors_are_reported_with_codes() {
    let (addr, dir) = start("err");
    let mut c = connect(addr);
    match c.publish("NOT VALID", b"x") {
        Err(NetError::Remote { code, .. }) => assert_eq!(code, pyxis_broker::net::ERR_INVALID_NAME),
        other => panic!("unexpected {other:?}"),
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn oversized_frame_is_refused_by_server() {
    let (addr, dir) = start("big");
    let mut c = connect(addr);
    let huge = vec![0u8; 2 * 1024 * 1024];
    // The server closes the connection on an oversized frame, so the request fails.
    assert!(c.publish("t", &huge).is_err());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn subscriber_receives_backlog_then_live_over_tcp() {
    let (addr, dir) = start("sub");
    let mut p = connect(addr);
    for i in 0..3u8 {
        p.publish("t", &[i]).unwrap();
    }
    let sub_conn = connect(addr);
    let mut sub = sub_conn.subscribe("t", 0).unwrap();
    for i in 0..3u8 {
        let m = sub.next_message().unwrap();
        assert_eq!((m.offset, m.payload.as_ref()), (i as u64, &[i][..]));
    }
    p.publish("t", &[9]).unwrap();
    let m = sub.next_message().unwrap();
    assert_eq!((m.offset, m.payload.as_ref()), (3, &[9u8][..]));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn server_refuses_to_start_without_a_strong_token() {
    let dir = std::env::temp_dir().join(std::format!("pyxis-net-notoken-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let broker = Arc::new(Broker::open(&dir, LogConfig::default()).unwrap());
    for token in [&b""[..], &b"short"[..]] {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let err = spawn_server(
            listener,
            Arc::clone(&broker),
            ServerConfig::default(),
            token,
        )
        .expect_err("token too short must be refused");
        assert_eq!(err.kind(), std::io::ErrorKind::InvalidInput);
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn wrong_token_is_refused() {
    let (addr, dir) = start("badtok");
    match Client::connect(addr, b"not-the-token-at-all") {
        Err(NetError::Remote { code, .. }) => assert_eq!(code, pyxis_broker::net::ERR_PROTOCOL),
        other => panic!("unexpected {:?}", other.err()),
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn request_before_auth_is_refused() {
    let (addr, dir) = start("noauth");
    // Send a PUBLISH frame as the first frame, with no AUTH.
    let mut s = std::net::TcpStream::connect(addr).unwrap();
    let body = [pyxis_broker::net::OP_PUBLISH, 1, b't', b'x'];
    let mut frame = (body.len() as u32).to_be_bytes().to_vec();
    frame.extend_from_slice(&body);
    s.write_all(&frame).unwrap();
    let mut hdr = [0u8; 4];
    s.read_exact(&mut hdr).unwrap();
    let mut resp = vec![0u8; u32::from_be_bytes(hdr) as usize];
    s.read_exact(&mut resp).unwrap();
    assert_eq!(resp[0], pyxis_broker::net::RESP_ERR);
    // The server has closed the connection after refusing it.
    let mut rest = Vec::new();
    assert_eq!(s.read_to_end(&mut rest).unwrap_or(0), 0);
    // The publish was not applied: a correctly authenticated client sees an empty topic.
    let mut c = connect(addr);
    assert!(c.fetch("t", 0, 10).unwrap().is_empty());
    let _ = std::fs::remove_dir_all(dir);
}
