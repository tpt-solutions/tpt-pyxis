// Copyright (c) 2026 TPT Solutions
// SPDX-License-Identifier: MIT OR Apache-2.0
//! RFC 6455 WebSocket server side: opening handshake, frame codec, and message assembly.
//!
//! Scope: text and binary messages, fragmentation, ping/pong, close. Extensions
//! (permessage-deflate) are not negotiated. Clients must mask their frames, as the RFC requires.

use crate::base64;
use crate::sha1::sha1;
use std::io::{self, Read, Write};

/// GUID appended to the client key (RFC 6455 section 1.3).
pub const ACCEPT_GUID: &str = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11";

/// Opcodes.
pub const OP_CONTINUATION: u8 = 0x0;
/// Text frame.
pub const OP_TEXT: u8 = 0x1;
/// Binary frame.
pub const OP_BINARY: u8 = 0x2;
/// Close frame.
pub const OP_CLOSE: u8 = 0x8;
/// Ping frame.
pub const OP_PING: u8 = 0x9;
/// Pong frame.
pub const OP_PONG: u8 = 0xA;

/// Close status codes used by the server.
pub const CLOSE_NORMAL: u16 = 1000;
/// Protocol error.
pub const CLOSE_PROTOCOL: u16 = 1002;
/// Unsupported data type.
pub const CLOSE_UNSUPPORTED: u16 = 1003;
/// Message too big.
pub const CLOSE_TOO_BIG: u16 = 1009;

/// WebSocket-layer error.
#[derive(Debug)]
pub enum WsError {
    /// Socket error (including timeouts).
    Io(io::Error),
    /// Peer broke the protocol. The message explains which rule.
    Protocol(&'static str),
    /// A frame or message exceeds the configured limit.
    TooLarge,
    /// Text message is not valid UTF-8.
    InvalidUtf8,
}

impl From<io::Error> for WsError {
    fn from(e: io::Error) -> Self {
        WsError::Io(e)
    }
}

/// Size limits applied while reading.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// Largest single frame payload.
    pub max_frame: usize,
    /// Largest reassembled message.
    pub max_message: usize,
}

/// A complete application message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Message {
    /// Text message (valid UTF-8).
    Text(std::string::String),
    /// Binary message.
    Binary(Vec<u8>),
    /// Ping; the payload must be echoed in a pong.
    Ping(Vec<u8>),
    /// Unsolicited pong.
    Pong(Vec<u8>),
    /// Close request from the peer.
    Close(u16),
}

/// The fields of a request that matter for the handshake.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Handshake {
    /// The decoded `Sec-WebSocket-Key` (16 bytes).
    pub key: std::string::String,
}

/// Compute `Sec-WebSocket-Accept` for a client key.
pub fn accept_key(client_key: &str) -> std::string::String {
    let mut s = std::string::String::with_capacity(client_key.len() + ACCEPT_GUID.len());
    s.push_str(client_key);
    s.push_str(ACCEPT_GUID);
    base64::encode(&sha1(s.as_bytes()))
}

/// A parsed HTTP request head. Header names are lower-cased.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    /// Request target, for example `/ingest`.
    pub path: std::string::String,
    /// Headers as (lower-case name, trimmed value).
    pub headers: Vec<(std::string::String, std::string::String)>,
}

impl Request {
    /// First value of a header (name is matched in lower case).
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.as_str())
    }
}

/// Read one HTTP request head (up to the blank line), at most `max_bytes` long.
/// Only `GET` is accepted.
pub fn read_request<R: Read>(r: &mut R, max_bytes: usize) -> Result<Request, WsError> {
    let mut buf = Vec::with_capacity(512);
    let mut byte = [0u8; 1];
    loop {
        if r.read(&mut byte)? == 0 {
            return Err(WsError::Protocol("connection closed during handshake"));
        }
        buf.push(byte[0]);
        if buf.ends_with(b"\r\n\r\n") {
            break;
        }
        if buf.len() > max_bytes {
            return Err(WsError::TooLarge);
        }
    }
    let text =
        std::str::from_utf8(&buf).map_err(|_| WsError::Protocol("handshake is not ASCII"))?;
    let mut lines = text.split("\r\n");
    let request_line = lines.next().unwrap_or("");
    let mut parts = request_line.split(' ');
    let (method, path, version) = (parts.next(), parts.next(), parts.next());
    if method != Some("GET") || version != Some("HTTP/1.1") {
        return Err(WsError::Protocol("expected GET ... HTTP/1.1"));
    }
    let path = path.ok_or(WsError::Protocol("missing request target"))?;

    let mut headers = Vec::new();
    for line in lines {
        if line.is_empty() {
            break;
        }
        let (name, value) = line
            .split_once(':')
            .ok_or(WsError::Protocol("malformed header"))?;
        headers.push((name.trim().to_ascii_lowercase(), value.trim().to_string()));
    }
    Ok(Request {
        path: path.to_string(),
        headers,
    })
}

/// Check that a request is a valid RFC 6455 opening handshake.
pub fn upgrade_handshake(req: &Request) -> Result<Handshake, WsError> {
    let upgrade = req
        .header("upgrade")
        .is_some_and(|v| v.eq_ignore_ascii_case("websocket"));
    if !upgrade {
        return Err(WsError::Protocol("missing Upgrade: websocket"));
    }
    let connection_upgrade = req.header("connection").is_some_and(|v| {
        v.split(',')
            .any(|t| t.trim().eq_ignore_ascii_case("upgrade"))
    });
    if !connection_upgrade {
        return Err(WsError::Protocol("missing Connection: Upgrade"));
    }
    if req.header("sec-websocket-version") != Some("13") {
        return Err(WsError::Protocol("unsupported Sec-WebSocket-Version"));
    }
    let key = req
        .header("sec-websocket-key")
        .ok_or(WsError::Protocol("missing Sec-WebSocket-Key"))?;
    if base64::decode(key).map(|k| k.len()) != Some(16) {
        return Err(WsError::Protocol(
            "Sec-WebSocket-Key must decode to 16 bytes",
        ));
    }
    Ok(Handshake {
        key: key.to_string(),
    })
}

/// Read and validate an upgrade request in one step.
pub fn read_handshake<R: Read>(r: &mut R, max_bytes: usize) -> Result<Handshake, WsError> {
    let req = read_request(r, max_bytes)?;
    upgrade_handshake(&req)
}

/// The 101 response for a validated handshake.
pub fn handshake_response(hs: &Handshake) -> std::string::String {
    std::format!(
        "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {}\r\n\r\n",
        accept_key(&hs.key)
    )
}

/// Write a complete HTTP/1.1 response with a body, then close.
pub fn write_http_response<W: Write>(
    w: &mut W,
    status: u16,
    reason: &str,
    content_type: &str,
    body: &str,
) -> io::Result<()> {
    write_http_response_with(w, status, reason, content_type, "", body)
}

/// As [`write_http_response`], with extra header lines. `extra` is either empty or lines that each
/// end in `\r\n`.
pub fn write_http_response_with<W: Write>(
    w: &mut W,
    status: u16,
    reason: &str,
    content_type: &str,
    extra: &str,
    body: &str,
) -> io::Result<()> {
    let head = std::format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\n{extra}Connection: close\r\n\r\n",
        body.len()
    );
    w.write_all(head.as_bytes())?;
    w.write_all(body.as_bytes())
}

/// Write a plain error response and nothing else.
pub fn write_http_error<W: Write>(w: &mut W, status: u16, reason: &str) -> io::Result<()> {
    let body = std::format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
    );
    w.write_all(body.as_bytes())
}

/// One raw frame, already unmasked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    /// Final fragment flag.
    pub fin: bool,
    /// Opcode.
    pub opcode: u8,
    /// Unmasked payload.
    pub payload: Vec<u8>,
}

/// Read one client frame. Enforces masking, reserved bits, control-frame rules and `max_payload`.
pub fn read_frame<R: Read>(r: &mut R, max_payload: usize) -> Result<Frame, WsError> {
    let mut head = [0u8; 2];
    r.read_exact(&mut head)?;
    let fin = head[0] & 0x80 != 0;
    if head[0] & 0x70 != 0 {
        return Err(WsError::Protocol("reserved bits set"));
    }
    let opcode = head[0] & 0x0F;
    if !matches!(
        opcode,
        OP_CONTINUATION | OP_TEXT | OP_BINARY | OP_CLOSE | OP_PING | OP_PONG
    ) {
        return Err(WsError::Protocol("unknown opcode"));
    }
    let masked = head[1] & 0x80 != 0;
    if !masked {
        return Err(WsError::Protocol("client frames must be masked"));
    }
    let len = match head[1] & 0x7F {
        126 => {
            let mut b = [0u8; 2];
            r.read_exact(&mut b)?;
            u16::from_be_bytes(b) as u64
        }
        127 => {
            let mut b = [0u8; 8];
            r.read_exact(&mut b)?;
            let v = u64::from_be_bytes(b);
            if v & (1 << 63) != 0 {
                return Err(WsError::Protocol("64-bit length has high bit set"));
            }
            v
        }
        n => n as u64,
    };
    let is_control = opcode & 0x08 != 0;
    if is_control && (!fin || len > 125) {
        return Err(WsError::Protocol("invalid control frame"));
    }
    if len > max_payload as u64 {
        return Err(WsError::TooLarge);
    }
    let mut mask = [0u8; 4];
    r.read_exact(&mut mask)?;
    let mut payload = vec![0u8; len as usize];
    r.read_exact(&mut payload)?;
    for (i, b) in payload.iter_mut().enumerate() {
        *b ^= mask[i % 4];
    }
    Ok(Frame {
        fin,
        opcode,
        payload,
    })
}

/// Encode a server frame (unmasked, FIN set) into a byte vector.
pub fn encode_frame(opcode: u8, payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(payload.len() + 10);
    out.push(0x80 | opcode);
    let len = payload.len();
    if len < 126 {
        out.push(len as u8);
    } else if len <= u16::MAX as usize {
        out.push(126);
        out.extend_from_slice(&(len as u16).to_be_bytes());
    } else {
        out.push(127);
        out.extend_from_slice(&(len as u64).to_be_bytes());
    }
    out.extend_from_slice(payload);
    out
}

/// Write a server frame.
pub fn write_frame<W: Write>(w: &mut W, opcode: u8, payload: &[u8]) -> io::Result<()> {
    w.write_all(&encode_frame(opcode, payload))
}

/// Read the next application message, reassembling fragments and handling control frames.
pub fn read_message<R: Read>(r: &mut R, limits: Limits) -> Result<Message, WsError> {
    let mut opcode_in_progress: Option<u8> = None;
    let mut buf: Vec<u8> = Vec::new();
    loop {
        let f = read_frame(r, limits.max_frame)?;
        match f.opcode {
            OP_PING => return Ok(Message::Ping(f.payload)),
            OP_PONG => return Ok(Message::Pong(f.payload)),
            OP_CLOSE => {
                let code = if f.payload.len() >= 2 {
                    u16::from_be_bytes([f.payload[0], f.payload[1]])
                } else {
                    CLOSE_NORMAL
                };
                return Ok(Message::Close(code));
            }
            OP_TEXT | OP_BINARY => {
                if opcode_in_progress.is_some() {
                    return Err(WsError::Protocol(
                        "new data frame during fragmented message",
                    ));
                }
                opcode_in_progress = Some(f.opcode);
            }
            OP_CONTINUATION => {
                if opcode_in_progress.is_none() {
                    return Err(WsError::Protocol("continuation without a message"));
                }
            }
            _ => return Err(WsError::Protocol("unexpected opcode")),
        }
        if buf.len() + f.payload.len() > limits.max_message {
            return Err(WsError::TooLarge);
        }
        buf.extend_from_slice(&f.payload);
        if f.fin {
            return match opcode_in_progress {
                Some(OP_TEXT) => std::string::String::from_utf8(buf)
                    .map(Message::Text)
                    .map_err(|_| WsError::InvalidUtf8),
                _ => Ok(Message::Binary(buf)),
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn rfc6455_accept_key_example() {
        assert_eq!(
            accept_key("dGhlIHNhbXBsZSBub25jZQ=="),
            "s3pPLMBiTxaQ9kYGzzhZRbK+xOo="
        );
    }

    #[test]
    fn rfc6455_unmasked_and_masked_hello() {
        // Section 5.7: single-frame text "Hello" from the server (unmasked) and from a client (masked).
        assert_eq!(
            encode_frame(OP_TEXT, b"Hello"),
            [0x81, 0x05, 0x48, 0x65, 0x6c, 0x6c, 0x6f]
        );
        let masked = [
            0x81, 0x85, 0x37, 0xfa, 0x21, 0x3d, 0x7f, 0x9f, 0x4d, 0x51, 0x58,
        ];
        let f = read_frame(&mut Cursor::new(masked), 1024).unwrap();
        assert_eq!(
            f,
            Frame {
                fin: true,
                opcode: OP_TEXT,
                payload: b"Hello".to_vec()
            }
        );
    }

    #[test]
    fn rfc6455_fragmented_message() {
        // "Hel" (text, FIN=0) then "lo" (continuation, FIN=1), both masked with key 37 fa 21 3d.
        let mut wire = vec![0x01, 0x83, 0x37, 0xfa, 0x21, 0x3d];
        for (i, b) in b"Hel".iter().enumerate() {
            wire.push(b ^ [0x37, 0xfa, 0x21, 0x3d][i]);
        }
        wire.extend_from_slice(&[0x80, 0x82, 0x37, 0xfa, 0x21, 0x3d]);
        for (i, b) in b"lo".iter().enumerate() {
            wire.push(b ^ [0x37, 0xfa, 0x21, 0x3d][i]);
        }
        let msg = read_message(
            &mut Cursor::new(wire),
            Limits {
                max_frame: 64,
                max_message: 64,
            },
        )
        .unwrap();
        assert_eq!(msg, Message::Text("Hello".into()));
    }

    #[test]
    fn rejects_unmasked_client_frame() {
        let wire = [0x81, 0x05, b'H', b'e', b'l', b'l', b'o'];
        assert!(matches!(
            read_frame(&mut Cursor::new(wire), 64),
            Err(WsError::Protocol(_))
        ));
    }

    #[test]
    fn rejects_oversized_frame_before_allocating() {
        // Declares a 2^40-byte payload.
        let wire = [0x82, 0xFF, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        assert!(matches!(
            read_frame(&mut Cursor::new(wire), 1 << 20),
            Err(WsError::TooLarge)
        ));
    }

    #[test]
    fn rejects_fragmented_control_frame_and_reserved_bits() {
        let mut wire = vec![0x09, 0x80, 0, 0, 0, 0];
        assert!(matches!(
            read_frame(&mut Cursor::new(&wire), 64),
            Err(WsError::Protocol(_))
        ));
        wire = vec![0xC1, 0x80, 0, 0, 0, 0];
        assert!(matches!(
            read_frame(&mut Cursor::new(&wire), 64),
            Err(WsError::Protocol(_))
        ));
    }

    #[test]
    fn extended_lengths_round_trip() {
        for n in [0usize, 125, 126, 65_535, 65_536] {
            let payload = vec![0x5A; n];
            let mut wire = encode_frame(OP_BINARY, &payload);
            // Re-mask as a client would: set MASK bit and append key + masked payload.
            let key = [1u8, 2, 3, 4];
            let len_field = wire[1] & 0x7F;
            let header_len = match len_field {
                126 => 4,
                127 => 10,
                _ => 2,
            };
            let body: Vec<u8> = wire.split_off(header_len);
            wire[1] |= 0x80;
            wire.extend_from_slice(&key);
            wire.extend(body.iter().enumerate().map(|(i, b)| b ^ key[i % 4]));
            let f = read_frame(&mut Cursor::new(&wire), 1 << 20).unwrap();
            assert_eq!(f.payload, payload, "len {n}");
        }
    }

    #[test]
    fn handshake_validation() {
        let req = "GET /ingest HTTP/1.1\r\nHost: x\r\nUpgrade: websocket\r\nConnection: keep-alive, Upgrade\r\nSec-WebSocket-Version: 13\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\r\n";
        let hs = read_handshake(&mut Cursor::new(req), 4096).unwrap();
        assert!(
            handshake_response(&hs).contains("Sec-WebSocket-Accept: s3pPLMBiTxaQ9kYGzzhZRbK+xOo=")
        );

        let bad_version = req.replace("Version: 13", "Version: 8");
        assert!(read_handshake(&mut Cursor::new(bad_version), 4096).is_err());
        let bad_key = req.replace("dGhlIHNhbXBsZSBub25jZQ==", "c2hvcnQ=");
        assert!(read_handshake(&mut Cursor::new(bad_key), 4096).is_err());
        assert!(matches!(
            read_handshake(&mut Cursor::new(req), 40),
            Err(WsError::TooLarge)
        ));
    }

    #[test]
    fn ping_is_returned_without_waiting_for_the_message_to_finish() {
        let mut wire = vec![0x89, 0x80, 0, 0, 0, 0];
        wire.extend_from_slice(&[0x81, 0x80, 0, 0, 0, 0]);
        let mut c = Cursor::new(wire);
        assert_eq!(
            read_message(
                &mut c,
                Limits {
                    max_frame: 64,
                    max_message: 64
                }
            )
            .unwrap(),
            Message::Ping(vec![])
        );
    }
}
