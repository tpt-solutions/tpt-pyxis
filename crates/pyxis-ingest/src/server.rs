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
//! **TLS.** [`serve_with`] and [`spawn_with`] take an optional rustls server config.
//! With one, every connection does a TLS handshake before the HTTP request; without
//! one, connections are plain TCP. The config comes from [`crate::tls`], which uses
//! the tpt-crypto provider. That provider is not audited (see the security review).

use crate::pipeline::{Pipeline, Sink};
use crate::ws::{self, Limits, Message, WsError};
use rustls::{ServerConfig as TlsConfig, ServerConnection, StreamOwned};
use std::collections::HashMap;
use std::io::{self, Read, Write};
use std::net::{IpAddr, Shutdown, TcpListener, TcpStream};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::sync::Mutex;
use std::thread::{self, JoinHandle};
use std::time::Duration;

/// What a connection reads and writes: plain TCP, or TLS over TCP.
pub trait Transport: Read + Write {
    /// Set the read timeout on the underlying socket.
    fn set_read_timeout(&mut self, timeout: Option<Duration>) -> io::Result<()>;
    /// Send any pending TLS close, then shut down the write side of the socket.
    fn finish_writes(&mut self);
    /// Extra response header lines for this transport (each ending in `\r\n`). TLS adds HSTS.
    fn extra_headers(&self) -> &'static str {
        ""
    }
}

impl Transport for TcpStream {
    fn set_read_timeout(&mut self, timeout: Option<Duration>) -> io::Result<()> {
        TcpStream::set_read_timeout(self, timeout)
    }

    fn finish_writes(&mut self) {
        let _ = self.shutdown(Shutdown::Write);
    }
}

/// A TLS server connection over a TCP socket.
pub struct TlsTransport(StreamOwned<ServerConnection, TcpStream>);

impl Read for TlsTransport {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.0.read(buf)
    }
}

impl Write for TlsTransport {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}

impl Transport for TlsTransport {
    fn set_read_timeout(&mut self, timeout: Option<Duration>) -> io::Result<()> {
        self.0.sock.set_read_timeout(timeout)
    }

    fn extra_headers(&self) -> &'static str {
        // One year. Only sent over TLS: HSTS over plain HTTP has no effect and is not allowed.
        "Strict-Transport-Security: max-age=31536000\r\n"
    }

    fn finish_writes(&mut self) {
        self.0.conn.send_close_notify();
        let _ = self.0.conn.complete_io(&mut self.0.sock);
        let _ = self.0.sock.shutdown(Shutdown::Write);
    }
}

/// Server limits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ServerConfig {
    /// Simultaneous connections. Extra connections get HTTP 503.
    pub max_connections: usize,
    /// Simultaneous connections from one source address (security review S5).
    pub max_per_address: usize,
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
            max_per_address: 8,
            handshake_timeout: Duration::from_secs(5),
            idle_timeout: Duration::from_secs(120),
            max_handshake_bytes: 8 * 1024,
            max_frame: 64 * 1024,
            max_message: 64 * 1024,
        }
    }
}

/// Start the accept loop on a background thread and return its handle. Plain TCP.
pub fn spawn<S>(
    listener: TcpListener,
    pipeline: Arc<Pipeline<S>>,
    cfg: ServerConfig,
) -> io::Result<JoinHandle<()>>
where
    S: Sink + 'static,
{
    spawn_with(listener, pipeline, cfg, None)
}

/// Like [`spawn`], but with TLS when `tls` is given.
pub fn spawn_with<S>(
    listener: TcpListener,
    pipeline: Arc<Pipeline<S>>,
    cfg: ServerConfig,
    tls: Option<Arc<TlsConfig>>,
) -> io::Result<JoinHandle<()>>
where
    S: Sink + 'static,
{
    let per_address: Arc<Mutex<HashMap<IpAddr, usize>>> = Arc::new(Mutex::new(HashMap::new()));
    Ok(thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = match stream {
                Ok(s) => s,
                Err(_) => continue,
            };
            let metrics = pipeline.metrics();
            let peer = stream.peer_addr().ok().map(|a| a.ip());
            let over_total =
                metrics.connections_active.load(Ordering::SeqCst) >= cfg.max_connections;
            let over_address = peer.is_some_and(|ip| {
                let map = per_address.lock().unwrap_or_else(|e| e.into_inner());
                map.get(&ip).copied().unwrap_or(0) >= cfg.max_per_address
            });
            if over_total || over_address {
                metrics.connections_refused.fetch_add(1, Ordering::SeqCst);
                // Refuse on its own thread, so a slow peer cannot stall the accept loop.
                thread::spawn(move || respond_and_close(&mut stream, 503, "Service Unavailable"));
                continue;
            }
            metrics.connections_active.fetch_add(1, Ordering::SeqCst);
            if let Some(ip) = peer {
                *per_address
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .entry(ip)
                    .or_insert(0) += 1;
            }
            let pipeline = Arc::clone(&pipeline);
            let per_address = Arc::clone(&per_address);
            let tls = tls.clone();
            thread::spawn(move || {
                let _ = serve_connection(stream, &pipeline, cfg, tls.clone());
                pipeline
                    .metrics()
                    .connections_active
                    .fetch_sub(1, Ordering::SeqCst);
                if let Some(ip) = peer {
                    let mut map = per_address.lock().unwrap_or_else(|e| e.into_inner());
                    if let Some(n) = map.get_mut(&ip) {
                        *n -= 1;
                        if *n == 0 {
                            map.remove(&ip);
                        }
                    }
                }
            });
        }
    }))
}

/// Run the accept loop on the current thread. Plain TCP.
pub fn serve<S>(
    listener: TcpListener,
    pipeline: Arc<Pipeline<S>>,
    cfg: ServerConfig,
) -> io::Result<()>
where
    S: Sink + 'static,
{
    serve_with(listener, pipeline, cfg, None)
}

/// Like [`serve`], but with TLS when `tls` is given.
pub fn serve_with<S>(
    listener: TcpListener,
    pipeline: Arc<Pipeline<S>>,
    cfg: ServerConfig,
    tls: Option<Arc<TlsConfig>>,
) -> io::Result<()>
where
    S: Sink + 'static,
{
    spawn_with(listener, pipeline, cfg, tls)?
        .join()
        .map_err(|_| io::Error::other("accept thread panicked"))
}

/// Send a close frame, then half-close and drain what the peer still sends for a
/// short while. Dropping the socket with unread data would send a TCP RST, which
/// can discard the close frame before the peer reads it.
fn close_with<T: Transport>(stream: &mut T, code: u16) {
    let _ = ws::write_frame(stream, ws::OP_CLOSE, &code.to_be_bytes());
    half_close_and_drain(stream);
}

/// Half-close the write side, then read and discard what the peer sends for a short time.
fn half_close_and_drain<T: Transport>(stream: &mut T) {
    stream.finish_writes();
    let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
    let mut sink = [0u8; 1024];
    let mut drained = 0usize;
    while drained < 64 * 1024 {
        match stream.read(&mut sink) {
            Ok(0) | Err(_) => break,
            Ok(n) => drained += n,
        }
    }
}

/// Send an HTTP error and close without resetting the peer (see `close_with`).
fn respond_and_close<T: Transport>(stream: &mut T, status: u16, reason: &str) {
    let _ = ws::write_http_error(stream, status, reason);
    half_close_and_drain(stream);
}

/// Wrap the socket in TLS if configured, then run the connection.
fn serve_connection<S: Sink>(
    stream: TcpStream,
    pipeline: &Pipeline<S>,
    cfg: ServerConfig,
    tls: Option<Arc<TlsConfig>>,
) -> io::Result<()> {
    stream.set_nodelay(true)?;
    match tls {
        None => connection(stream, pipeline, cfg),
        Some(config) => {
            let conn =
                ServerConnection::new(config).map_err(|e| io::Error::other(e.to_string()))?;
            connection(TlsTransport(StreamOwned::new(conn, stream)), pipeline, cfg)
        }
    }
}

fn connection<T: Transport, S: Sink>(
    mut stream: T,
    pipeline: &Pipeline<S>,
    cfg: ServerConfig,
) -> io::Result<()> {
    stream.set_read_timeout(Some(cfg.handshake_timeout))?;
    let req = match ws::read_request(&mut stream, cfg.max_handshake_bytes) {
        Ok(req) => req,
        Err(WsError::TooLarge) => {
            pipeline
                .metrics()
                .handshakes_failed
                .fetch_add(1, Ordering::SeqCst);
            respond_and_close(&mut stream, 431, "Request Header Fields Too Large");
            return Ok(());
        }
        Err(_) => {
            pipeline
                .metrics()
                .handshakes_failed
                .fetch_add(1, Ordering::SeqCst);
            respond_and_close(&mut stream, 400, "Bad Request");
            return Ok(());
        }
    };

    match req.path.as_str() {
        "/healthz" => {
            let extra = stream.extra_headers();
            let result =
                ws::write_http_response_with(&mut stream, 200, "OK", "text/plain", extra, "ok\n");
            // Send TLS close_notify, so the peer sees a clean end of stream.
            stream.finish_writes();
            return result;
        }
        "/metrics" => {
            let body = pipeline.metrics().render();
            let extra = stream.extra_headers();
            let result = ws::write_http_response_with(
                &mut stream,
                200,
                "OK",
                "text/plain; version=0.0.4",
                extra,
                &body,
            );
            stream.finish_writes();
            return result;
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
            respond_and_close(&mut stream, 400, "Bad Request");
            return Ok(());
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
            Err(WsError::Io(_)) => {
                stream.finish_writes();
                return Ok(());
            }
        }
    }
}
