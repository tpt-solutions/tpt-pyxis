// Copyright (c) 2026 TPT Solutions
// SPDX-License-Identifier: MIT OR Apache-2.0
//! `pyxis-broker`: the internal durable log with fan-out.
//!
//! * [`log`]: append-only segment files with per-record CRC-32, crash recovery,
//!   retention, and consumer offsets.
//! * [`broker`]: named topics, in-process subscriptions with bounded queues
//!   (publishers block when a subscriber falls behind).
//! * [`net`]: length-prefixed TCP framing for remote publishers and subscribers.
//!
//! Dependencies: TLS only (`rustls` with the tpt-crypto provider) for the TCP front end.

#![forbid(unsafe_code)]

pub mod broker;
pub mod crc32;
pub mod log;
pub mod net;
pub mod tls;

use std::fmt;
use std::io;

/// Errors from the log, the broker and the network layer.
#[derive(Debug)]
pub enum BrokerError {
    /// Underlying I/O failure.
    Io(io::Error),
    /// Topic or consumer name is not allowed.
    InvalidName(String),
    /// The requested offset has been removed by retention.
    Expired {
        /// Oldest offset still available.
        earliest: u64,
    },
    /// On-disk data is damaged somewhere other than a torn tail.
    Corrupt {
        /// Base offset of the damaged segment (0 when unknown).
        segment: u64,
        /// Byte position of the damage.
        position: u64,
    },
    /// Payload exceeds the record size limit.
    TooLarge(usize),
    /// The subscription's publisher side has gone away.
    Disconnected,
}

impl fmt::Display for BrokerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            BrokerError::Io(e) => write!(f, "i/o error: {e}"),
            BrokerError::InvalidName(n) => write!(f, "invalid name: {n:?}"),
            BrokerError::Expired { earliest } => {
                write!(f, "offset expired; earliest is {earliest}")
            }
            BrokerError::Corrupt { segment, position } => {
                write!(f, "corrupt data in segment {segment} at byte {position}")
            }
            BrokerError::TooLarge(n) => write!(f, "payload of {n} bytes is too large"),
            BrokerError::Disconnected => write!(f, "disconnected"),
        }
    }
}

impl std::error::Error for BrokerError {}

impl From<io::Error> for BrokerError {
    fn from(e: io::Error) -> Self {
        BrokerError::Io(e)
    }
}
