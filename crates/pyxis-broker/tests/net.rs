// Copyright (c) 2026 TPT Solutions
// SPDX-License-Identifier: MIT OR Apache-2.0
//! TCP front end: publish, fetch, commit, and streaming subscription over loopback.

use pyxis_broker::broker::Broker;
use pyxis_broker::log::LogConfig;
use pyxis_broker::net::{spawn_server, Client, NetError, ServerConfig};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::Arc;

fn start(tag: &str) -> (std::net::SocketAddr, PathBuf) {
    let dir = std::env::temp_dir().join(std::format!("pyxis-net-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let broker = Arc::new(Broker::open(&dir, LogConfig::default()).unwrap());
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    spawn_server(listener, broker, ServerConfig::default()).unwrap();
    (addr, dir)
}

#[test]
fn publish_fetch_commit_round_trip() {
    let (addr, dir) = start("rt");
    let mut c = Client::connect(addr).unwrap();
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
    let mut c = Client::connect(addr).unwrap();
    match c.publish("NOT VALID", b"x") {
        Err(NetError::Remote { code, .. }) => assert_eq!(code, pyxis_broker::net::ERR_INVALID_NAME),
        other => panic!("unexpected {other:?}"),
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn oversized_frame_is_refused_by_server() {
    let (addr, dir) = start("big");
    let mut c = Client::connect(addr).unwrap();
    let huge = vec![0u8; 2 * 1024 * 1024];
    // The server closes the connection on an oversized frame, so the request fails.
    assert!(c.publish("t", &huge).is_err());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn subscriber_receives_backlog_then_live_over_tcp() {
    let (addr, dir) = start("sub");
    let mut p = Client::connect(addr).unwrap();
    for i in 0..3u8 {
        p.publish("t", &[i]).unwrap();
    }
    let sub_conn = Client::connect(addr).unwrap();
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
