// Copyright (c) 2026 TPT Solutions
// SPDX-License-Identifier: MIT OR Apache-2.0
//! Accept loop and per-connection handling.
//!
//! One listener serves three things, chosen by the request target:
//! * `/healthz`: `200 ok`, for liveness checks;
//! * `/metrics`: Prometheus-format counters;
//! * anything else with a valid `Upgrade: websocket` header: the ingest WebSocket.
//!
//! The health and metrics endpoints are unauthenticated. Keep the listener on a
//! private interface until TLS and access control are in place.
//!
//! Limits (all configurable): connection count, handshake timeout, handshake
//! size, frame and message size, and idle timeout. A thread serves each connection.
//!
//! **TLS is not implemented here.** The Phase 0 plan is rustls with the tpt-crypto
//! provider, which needs the Phase 1 audit. Until then, bind to loopback or
//! a private network only.

use crate::pipeline::{Pipeline, Sink};
use crate::ws::{self, Limits, Message, WsError};
use std::io::{self, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Duration;

/// Server limits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ServerConfig {
    /// Simultaneous connections. Extra connections get HTTP 503.
    pub max_connections: usize,
    /// Time allowed for the request head.
    pub handshake_timeout: Duration,
    /// Time a connection may stay silent before it is dropped.
    pub idle_timeout: Duration,
    /// Largest request head, in bytes.
    pub max_handshake_bytes: usize,
    /// Largest single frame payload.
    pub max_frame: usize,
    /// Largest reassembled message.
    pub max_message: usize,
}

impl Default for ServerConfig {
    fn default() -> Self {
        ServerConfig {
            max_connections: 64,
            handshake_timeout: Duration::from_secs(5),
            idle_timeout: Duration::from_secs(120),
            max_handshake_bytes: 8 * 1024,
            max_frame: 64 * 1024,
            max_message: 64 * 1024,
        }
    }
}

/// Start the accept loop on a background thread and return its handle.
pub fn spawn<S>(
    listener: TcpListener,
    pipeline: Arc<Pipeline<S>>,
    cfg: ServerConfig,
) -> io::Result<JoinHandle<()>>
where
    S: Sink + 'static,
{
    Ok(thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = match stream {
                Ok(s) => s,
                Err(_) => continue,
            };
            let metrics = pipeline.metrics();
            if metrics.connections_active.load(Ordering::SeqCst) >= cfg.max_connections {
                metrics.connections_refused.fetch_add(1, Ordering::SeqCst);
                let _ = ws::write_http_error(&mut stream, 503, "Service Unavailable");
                continue;
            }
            metrics.connections_active.fetch_add(1, Ordering::SeqCst);
            let pipeline = Arc::clone(&pipeline);
            thread::spawn(move || {
                let _ = connection(stream, &pipeline, cfg);
                pipeline
                    .metrics()
                    .connections_active
                    .fetch_sub(1, Ordering::SeqCst);
            });
        }
    }))
}

/// Run the accept loop on the current thread.
pub fn serve<S>(
    listener: TcpListener,
    pipeline: Arc<Pipeline<S>>,
    cfg: ServerConfig,
) -> io::Result<()>
where
    S: Sink + 'static,
{
    spawn(listener, pipeline, cfg)?
        .join()
        .map_err(|_| io::Error::other("accept thread panicked"))
}

/// Send a close frame, then half-close and drain what the peer still sends for a
/// short while. Dropping the socket with unread data would send a TCP RST, which
/// can discard the close frame before the peer reads it.
fn close_with(stream: &mut TcpStream, code: u16) {
    let _ = ws::write_frame(stream, ws::OP_CLOSE, &code.to_be_bytes());
    let _ = stream.shutdown(Shutdown::Write);
    let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
    let mut sink = [0u8; 1024];
    let mut drained = 0usize;
    while drained < 64 * 1024 {
        match io::Read::read(stream, &mut sink) {
            Ok(0) | Err(_) => break,
            Ok(n) => drained += n,
        }
    }
}

fn connection<S: Sink>(
    mut stream: TcpStream,
    pipeline: &Pipeline<S>,
    cfg: ServerConfig,
) -> io::Result<()> {
    stream.set_nodelay(true)?;
    stream.set_read_timeout(Some(cfg.handshake_timeout))?;
    let req = match ws::read_request(&mut stream, cfg.max_handshake_bytes) {
        Ok(req) => req,
        Err(WsError::TooLarge) => {
            pipeline
                .metrics()
                .handshakes_failed
                .fetch_add(1, Ordering::SeqCst);
            return ws::write_http_error(&mut stream, 431, "Request Header Fields Too Large");
        }
        Err(_) => {
            pipeline
                .metrics()
                .handshakes_failed
                .fetch_add(1, Ordering::SeqCst);
            return ws::write_http_error(&mut stream, 400, "Bad Request");
        }
    };

    match req.path.as_str() {
        "/healthz" => {
            return ws::write_http_response(&mut stream, 200, "OK", "text/plain", "ok\n");
        }
        "/metrics" => {
            let body = pipeline.metrics().render();
            return ws::write_http_response(
                &mut stream,
                200,
                "OK",
                "text/plain; version=0.0.4",
                &body,
            );
        }
        _ => {}
    }

    let hs = match ws::upgrade_handshake(&req) {
        Ok(hs) => hs,
        Err(_) => {
            pipeline
                .metrics()
                .handshakes_failed
                .fetch_add(1, Ordering::SeqCst);
            return ws::write_http_error(&mut stream, 400, "Bad Request");
        }
    };
    stream.write_all(ws::handshake_response(&hs).as_bytes())?;
    stream.set_read_timeout(Some(cfg.idle_timeout))?;

    let limits = Limits {
        max_frame: cfg.max_frame,
        max_message: cfg.max_message,
    };
    loop {
        match ws::read_message(&mut stream, limits) {
            Ok(Message::Text(text)) => {
                let verdict = pipeline.process(&text);
                ws::write_frame(&mut stream, ws::OP_TEXT, verdict.to_json().as_bytes())?;
            }
            Ok(Message::Binary(_)) => {
                close_with(&mut stream, ws::CLOSE_UNSUPPORTED);
                return Ok(());
            }
            Ok(Message::Ping(p)) => ws::write_frame(&mut stream, ws::OP_PONG, &p)?,
            Ok(Message::Pong(_)) => {}
            Ok(Message::Close(_)) => {
                close_with(&mut stream, ws::CLOSE_NORMAL);
                return Ok(());
            }
            Err(WsError::TooLarge) => {
                close_with(&mut stream, ws::CLOSE_TOO_BIG);
                return Ok(());
            }
            Err(WsError::InvalidUtf8) => {
                close_with(&mut stream, ws::CLOSE_UNSUPPORTED);
                return Ok(());
            }
            Err(WsError::Protocol(_)) => {
                close_with(&mut stream, ws::CLOSE_PROTOCOL);
                return Ok(());
            }
            Err(WsError::Io(_)) => return Ok(()),
        }
    }
}
