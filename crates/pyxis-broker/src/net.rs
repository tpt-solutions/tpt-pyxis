// Copyright (c) 2026 TPT Solutions
// SPDX-License-Identifier: MIT OR Apache-2.0
//! TCP front end with custom length-prefixed framing.
//!
//! **Frame.** `[len: u32 BE][body]`. `len` is checked against the configured
//! maximum before the body is allocated.
//!
//! **Requests** (first body byte is the opcode; strings are `[len: u8][utf-8]`,
//! integers are big-endian):
//!
//! | op | name       | fields                                  | success response                          |
//! |----|------------|-----------------------------------------|-------------------------------------------|
//! | 01 | PUBLISH    | topic, payload (rest of frame)          | `80 [offset u64]`                          |
//! | 02 | FETCH      | topic, from u64, max u32                | `81 [count u32] {[offset u64][len u32][bytes]}*` |
//! | 03 | SUBSCRIBE  | topic, from u64                         | `80`, then `82 [offset u64][len u32][bytes]` per message |
//! | 04 | COMMIT     | topic, consumer, offset u64             | `80`                                      |
//! | 05 | COMMITTED  | topic, consumer                         | `80 [present u8][offset u64]`              |
//!
//! Errors: `ff [code u8][message utf-8]`. Codes: 1 invalid name, 2 expired offset,
//! 3 payload too large, 4 internal, 5 protocol.
//!
//! A SUBSCRIBE connection carries no further requests. Closing the socket ends it.

use crate::broker::{Broker, Message};
use crate::BrokerError;
use std::io::{self, Read, Write};
use std::net::{TcpListener, TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};

/// Opcodes.
pub const OP_PUBLISH: u8 = 0x01;
/// Opcodes.
pub const OP_FETCH: u8 = 0x02;
/// Opcodes.
pub const OP_SUBSCRIBE: u8 = 0x03;
/// Opcodes.
pub const OP_COMMIT: u8 = 0x04;
/// Opcodes.
pub const OP_COMMITTED: u8 = 0x05;

/// Response: success.
pub const RESP_OK: u8 = 0x80;
/// Response: fetch result.
pub const RESP_RECORDS: u8 = 0x81;
/// Response: pushed subscription message.
pub const RESP_MESSAGE: u8 = 0x82;
/// Response: error.
pub const RESP_ERR: u8 = 0xFF;

/// Error codes carried in `RESP_ERR`.
pub const ERR_INVALID_NAME: u8 = 1;
/// Error code: offset expired.
pub const ERR_EXPIRED: u8 = 2;
/// Error code: payload too large.
pub const ERR_TOO_LARGE: u8 = 3;
/// Error code: internal failure.
pub const ERR_INTERNAL: u8 = 4;
/// Error code: malformed request.
pub const ERR_PROTOCOL: u8 = 5;

/// Network-layer error (client side).
#[derive(Debug)]
pub enum NetError {
    /// Socket error.
    Io(io::Error),
    /// The peer sent something that does not follow the protocol.
    Protocol(&'static str),
    /// The server returned an error response.
    Remote {
        /// Error code (see module docs).
        code: u8,
        /// Server message.
        message: String,
    },
    /// A frame exceeds the configured limit.
    FrameTooLarge(usize),
}

impl From<io::Error> for NetError {
    fn from(e: io::Error) -> Self {
        NetError::Io(e)
    }
}

/// Server limits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ServerConfig {
    /// Largest accepted frame, in bytes (requests and responses).
    pub max_frame: usize,
    /// Simultaneous connections. Further connections are refused with an error frame.
    pub max_connections: usize,
    /// Queue depth per subscription. Publishers block when it is full.
    pub subscription_queue: usize,
}

impl Default for ServerConfig {
    fn default() -> Self {
        ServerConfig {
            max_frame: 1024 * 1024,
            max_connections: 64,
            subscription_queue: 1024,
        }
    }
}

fn read_frame<R: Read>(r: &mut R, max: usize) -> Result<Option<Vec<u8>>, NetError> {
    let mut hdr = [0u8; 4];
    let mut got = 0;
    while got < hdr.len() {
        match r.read(&mut hdr[got..]) {
            Ok(0) if got == 0 => return Ok(None),
            Ok(0) => return Err(NetError::Protocol("truncated frame header")),
            Ok(n) => got += n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e.into()),
        }
    }
    let len = u32::from_be_bytes(hdr) as usize;
    if len > max {
        return Err(NetError::FrameTooLarge(len));
    }
    let mut body = vec![0u8; len];
    r.read_exact(&mut body)?;
    Ok(Some(body))
}

fn write_frame<W: Write>(w: &mut W, body: &[u8]) -> Result<(), NetError> {
    let mut out = Vec::with_capacity(4 + body.len());
    out.extend_from_slice(&(body.len() as u32).to_be_bytes());
    out.extend_from_slice(body);
    w.write_all(&out)?;
    Ok(())
}

/// Cursor over a request body.
struct Reader<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], NetError> {
        let end = self
            .pos
            .checked_add(n)
            .ok_or(NetError::Protocol("length overflow"))?;
        if end > self.buf.len() {
            return Err(NetError::Protocol("short request"));
        }
        let s = &self.buf[self.pos..end];
        self.pos = end;
        Ok(s)
    }

    fn u8(&mut self) -> Result<u8, NetError> {
        Ok(self.take(1)?[0])
    }

    fn u32(&mut self) -> Result<u32, NetError> {
        let b = self.take(4)?;
        Ok(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn u64(&mut self) -> Result<u64, NetError> {
        let b = self.take(8)?;
        let mut a = [0u8; 8];
        a.copy_from_slice(b);
        Ok(u64::from_be_bytes(a))
    }

    fn str8(&mut self) -> Result<&'a str, NetError> {
        let n = self.u8()? as usize;
        std::str::from_utf8(self.take(n)?).map_err(|_| NetError::Protocol("string is not utf-8"))
    }

    fn rest(&mut self) -> &'a [u8] {
        let s = &self.buf[self.pos..];
        self.pos = self.buf.len();
        s
    }
}

fn put_str8(out: &mut Vec<u8>, s: &str) -> Result<(), NetError> {
    if s.len() > 255 {
        return Err(NetError::Protocol("string longer than 255 bytes"));
    }
    out.push(s.len() as u8);
    out.extend_from_slice(s.as_bytes());
    Ok(())
}

fn error_body(e: &BrokerError) -> Vec<u8> {
    let code = match e {
        BrokerError::InvalidName(_) => ERR_INVALID_NAME,
        BrokerError::Expired { .. } => ERR_EXPIRED,
        BrokerError::TooLarge(_) => ERR_TOO_LARGE,
        _ => ERR_INTERNAL,
    };
    let mut out = vec![RESP_ERR, code];
    out.extend_from_slice(std::format!("{e}").as_bytes());
    out
}

fn protocol_error(msg: &str) -> Vec<u8> {
    let mut out = vec![RESP_ERR, ERR_PROTOCOL];
    out.extend_from_slice(msg.as_bytes());
    out
}

/// Start the accept loop on a background thread. Each connection gets its own thread.
/// Connections beyond `max_connections` receive an error frame and are closed.
pub fn spawn_server(
    listener: TcpListener,
    broker: Arc<Broker>,
    cfg: ServerConfig,
) -> io::Result<JoinHandle<()>> {
    let active = Arc::new(AtomicUsize::new(0));
    Ok(thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = match stream {
                Ok(s) => s,
                Err(_) => continue,
            };
            if active.load(Ordering::SeqCst) >= cfg.max_connections {
                let _ = write_frame(&mut stream, &protocol_error("too many connections"));
                continue;
            }
            active.fetch_add(1, Ordering::SeqCst);
            let broker = Arc::clone(&broker);
            let active = Arc::clone(&active);
            thread::spawn(move || {
                let _ = handle(stream, &broker, &cfg);
                active.fetch_sub(1, Ordering::SeqCst);
            });
        }
    }))
}

fn handle(mut s: TcpStream, broker: &Broker, cfg: &ServerConfig) -> Result<(), NetError> {
    loop {
        let body = match read_frame(&mut s, cfg.max_frame)? {
            Some(b) => b,
            None => return Ok(()),
        };
        let mut r = Reader { buf: &body, pos: 0 };
        let op = r.u8()?;
        let reply = match op {
            OP_PUBLISH => {
                let topic = r.str8()?;
                let payload = r.rest();
                match broker.publish(topic, payload) {
                    Ok(off) => {
                        let mut out = vec![RESP_OK];
                        out.extend_from_slice(&off.to_be_bytes());
                        out
                    }
                    Err(e) => error_body(&e),
                }
            }
            OP_FETCH => {
                let topic = r.str8()?;
                let from = r.u64()?;
                let max = r.u32()? as usize;
                fetch_reply(broker, topic, from, max, cfg.max_frame)
            }
            OP_COMMIT => {
                let topic = r.str8()?;
                let consumer = r.str8()?;
                let offset = r.u64()?;
                match broker.commit(topic, consumer, offset) {
                    Ok(()) => vec![RESP_OK],
                    Err(e) => error_body(&e),
                }
            }
            OP_COMMITTED => {
                let topic = r.str8()?;
                let consumer = r.str8()?;
                match broker.committed(topic, consumer) {
                    Ok(Some(off)) => {
                        let mut out = vec![RESP_OK, 1];
                        out.extend_from_slice(&off.to_be_bytes());
                        out
                    }
                    Ok(None) => vec![RESP_OK, 0, 0, 0, 0, 0, 0, 0, 0, 0],
                    Err(e) => error_body(&e),
                }
            }
            OP_SUBSCRIBE => {
                let topic = r.str8()?;
                let from = r.u64()?;
                return subscribe_loop(&mut s, broker, topic, from, cfg);
            }
            _ => protocol_error("unknown opcode"),
        };
        write_frame(&mut s, &reply)?;
    }
}

fn fetch_reply(broker: &Broker, topic: &str, from: u64, max: usize, max_frame: usize) -> Vec<u8> {
    let msgs = match broker.read(topic, from, max) {
        Ok(m) => m,
        Err(e) => return error_body(&e),
    };
    // Include records until the response would exceed the frame limit.
    let mut body = vec![RESP_RECORDS, 0, 0, 0, 0];
    let mut count: u32 = 0;
    for m in &msgs {
        if body.len() + 12 + m.payload.len() > max_frame {
            break;
        }
        body.extend_from_slice(&m.offset.to_be_bytes());
        body.extend_from_slice(&(m.payload.len() as u32).to_be_bytes());
        body.extend_from_slice(&m.payload);
        count += 1;
    }
    body[1..5].copy_from_slice(&count.to_be_bytes());
    body
}

fn subscribe_loop(
    s: &mut TcpStream,
    broker: &Broker,
    topic: &str,
    from: u64,
    cfg: &ServerConfig,
) -> Result<(), NetError> {
    let mut sub = match broker.subscribe(topic, from, cfg.subscription_queue) {
        Ok(sub) => sub,
        Err(e) => {
            write_frame(s, &error_body(&e))?;
            return Ok(());
        }
    };
    write_frame(s, &[RESP_OK])?;
    loop {
        let m = match sub.recv() {
            Ok(m) => m,
            Err(e) => {
                write_frame(s, &error_body(&e))?;
                return Ok(());
            }
        };
        if m.payload.len() + 13 > cfg.max_frame {
            write_frame(s, &error_body(&BrokerError::TooLarge(m.payload.len())))?;
            return Ok(());
        }
        let mut body = Vec::with_capacity(13 + m.payload.len());
        body.push(RESP_MESSAGE);
        body.extend_from_slice(&m.offset.to_be_bytes());
        body.extend_from_slice(&(m.payload.len() as u32).to_be_bytes());
        body.extend_from_slice(&m.payload);
        write_frame(s, &body)?;
    }
}

/// Blocking client for publishers and fetchers.
pub struct Client {
    stream: TcpStream,
    max_frame: usize,
}

impl Client {
    /// Connect with the default frame limit.
    pub fn connect<A: ToSocketAddrs>(addr: A) -> Result<Client, NetError> {
        Ok(Client {
            stream: TcpStream::connect(addr)?,
            max_frame: ServerConfig::default().max_frame,
        })
    }

    fn request(&mut self, body: &[u8]) -> Result<Vec<u8>, NetError> {
        write_frame(&mut self.stream, body)?;
        let resp = read_frame(&mut self.stream, self.max_frame)?
            .ok_or(NetError::Protocol("connection closed"))?;
        check_ok(resp)
    }

    /// Publish; returns the offset.
    pub fn publish(&mut self, topic: &str, payload: &[u8]) -> Result<u64, NetError> {
        let mut req = vec![OP_PUBLISH];
        put_str8(&mut req, topic)?;
        req.extend_from_slice(payload);
        let resp = self.request(&req)?;
        // resp[0] is the status byte; the offset follows it.
        let b: [u8; 8] = resp
            .get(1..9)
            .and_then(|s| s.try_into().ok())
            .ok_or(NetError::Protocol("short offset"))?;
        Ok(u64::from_be_bytes(b))
    }

    /// Fetch up to `max` messages from `from`.
    pub fn fetch(&mut self, topic: &str, from: u64, max: u32) -> Result<Vec<Message>, NetError> {
        let mut req = vec![OP_FETCH];
        put_str8(&mut req, topic)?;
        req.extend_from_slice(&from.to_be_bytes());
        req.extend_from_slice(&max.to_be_bytes());
        let resp = self.request(&req)?;
        let mut r = Reader { buf: &resp, pos: 0 };
        if r.u8()? != RESP_RECORDS {
            return Err(NetError::Protocol("expected records"));
        }
        let count = r.u32()?;
        let mut out = Vec::with_capacity(count as usize);
        for _ in 0..count {
            let offset = r.u64()?;
            let len = r.u32()? as usize;
            let payload: std::sync::Arc<[u8]> = r.take(len)?.into();
            out.push(Message { offset, payload });
        }
        Ok(out)
    }

    /// Store a consumer's offset.
    pub fn commit(&mut self, topic: &str, consumer: &str, offset: u64) -> Result<(), NetError> {
        let mut req = vec![OP_COMMIT];
        put_str8(&mut req, topic)?;
        put_str8(&mut req, consumer)?;
        req.extend_from_slice(&offset.to_be_bytes());
        self.request(&req).map(|_| ())
    }

    /// Read a consumer's committed offset.
    pub fn committed(&mut self, topic: &str, consumer: &str) -> Result<Option<u64>, NetError> {
        let mut req = vec![OP_COMMITTED];
        put_str8(&mut req, topic)?;
        put_str8(&mut req, consumer)?;
        let resp = self.request(&req)?;
        // Layout: [status][present u8][offset u64].
        if resp.len() < 10 {
            return Err(NetError::Protocol("short committed reply"));
        }
        if resp[1] == 0 {
            return Ok(None);
        }
        let mut b = [0u8; 8];
        b.copy_from_slice(&resp[2..10]);
        Ok(Some(u64::from_be_bytes(b)))
    }

    /// Turn this connection into a subscription starting at `from`.
    pub fn subscribe(mut self, topic: &str, from: u64) -> Result<Subscriber, NetError> {
        let mut req = vec![OP_SUBSCRIBE];
        put_str8(&mut req, topic)?;
        req.extend_from_slice(&from.to_be_bytes());
        write_frame(&mut self.stream, &req)?;
        let resp = read_frame(&mut self.stream, self.max_frame)?
            .ok_or(NetError::Protocol("connection closed"))?;
        check_ok(resp)?;
        Ok(Subscriber {
            stream: self.stream,
            max_frame: self.max_frame,
        })
    }
}

fn check_ok(resp: Vec<u8>) -> Result<Vec<u8>, NetError> {
    match resp.first() {
        Some(&RESP_OK) | Some(&RESP_RECORDS) | Some(&RESP_MESSAGE) => Ok(resp),
        Some(&RESP_ERR) => {
            let code = resp.get(1).copied().unwrap_or(ERR_INTERNAL);
            let message = String::from_utf8_lossy(resp.get(2..).unwrap_or(&[])).into_owned();
            Err(NetError::Remote { code, message })
        }
        _ => Err(NetError::Protocol("unexpected response")),
    }
}

/// Receiving end of a subscription connection.
pub struct Subscriber {
    stream: TcpStream,
    max_frame: usize,
}

impl Subscriber {
    /// Block until the next pushed message.
    pub fn next_message(&mut self) -> Result<Message, NetError> {
        let body = read_frame(&mut self.stream, self.max_frame)?
            .ok_or(NetError::Protocol("connection closed"))?;
        let body = check_ok(body)?;
        let mut r = Reader { buf: &body, pos: 0 };
        if r.u8()? != RESP_MESSAGE {
            return Err(NetError::Protocol("expected message"));
        }
        let offset = r.u64()?;
        let len = r.u32()? as usize;
        let payload: std::sync::Arc<[u8]> = r.take(len)?.into();
        Ok(Message { offset, payload })
    }
}
