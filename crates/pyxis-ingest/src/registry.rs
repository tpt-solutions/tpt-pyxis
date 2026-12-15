// Copyright (c) 2026 TPT Solutions
// SPDX-License-Identifier: MIT OR Apache-2.0
//! Enrolled-device public key registry.
//!
//! Phase 0 storage is a plain text file, loaded once at start-up:
//!
//! ```text
//! # device_id              ed25519 public key (64 hex chars)
//! a1b2c3d4-0000-4000-8000-00000000abcd  d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a
//! ```
//!
//! Blank lines and `#` comments are ignored. Duplicate device ids are an error.
//! A database-backed registry replaces this when enrolment and revocation land
//! (see docs/decisions).

use pyxis_core::sign::{hex_decode, PUBLIC_KEY_LEN};
use pyxis_core::utp::MAX_DEVICE_ID_LEN;
use std::collections::HashMap;
use std::fmt;
use std::path::Path;

/// Map from device id to Ed25519 public key.
#[derive(Debug, Default, Clone)]
pub struct Registry {
    keys: HashMap<std::string::String, [u8; PUBLIC_KEY_LEN]>,
}

/// Registry load error, with the line number where applicable.
#[derive(Debug)]
pub enum RegistryError {
    /// The file could not be read.
    Io(std::io::Error),
    /// A line is malformed.
    Line {
        /// 1-based line number.
        line: usize,
        /// What is wrong with it.
        problem: &'static str,
    },
    /// The same device id appears twice.
    Duplicate {
        /// 1-based line number of the second occurrence.
        line: usize,
    },
}

impl fmt::Display for RegistryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RegistryError::Io(e) => write!(f, "cannot read registry: {e}"),
            RegistryError::Line { line, problem } => write!(f, "registry line {line}: {problem}"),
            RegistryError::Duplicate { line } => {
                write!(f, "registry line {line}: duplicate device id")
            }
        }
    }
}

impl std::error::Error for RegistryError {}

impl Registry {
    /// Parse registry text.
    pub fn parse(text: &str) -> Result<Registry, RegistryError> {
        let mut keys = HashMap::new();
        for (i, raw) in text.lines().enumerate() {
            let line_no = i + 1;
            let line = raw.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let mut parts = line.split_whitespace();
            let (id, key_hex) = match (parts.next(), parts.next(), parts.next()) {
                (Some(id), Some(k), None) => (id, k),
                _ => {
                    return Err(RegistryError::Line {
                        line: line_no,
                        problem: "expected two fields",
                    })
                }
            };
            if id.is_empty()
                || id.len() > MAX_DEVICE_ID_LEN
                || !id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_' || b == b':')
            {
                return Err(RegistryError::Line {
                    line: line_no,
                    problem: "invalid device id",
                });
            }
            let key: [u8; PUBLIC_KEY_LEN] = hex_decode(key_hex).ok_or(RegistryError::Line {
                line: line_no,
                problem: "public key must be 64 hex chars",
            })?;
            if keys.insert(id.to_string(), key).is_some() {
                return Err(RegistryError::Duplicate { line: line_no });
            }
        }
        Ok(Registry { keys })
    }

    /// Load and parse a registry file.
    pub fn load(path: &Path) -> Result<Registry, RegistryError> {
        let text = std::fs::read_to_string(path).map_err(RegistryError::Io)?;
        Registry::parse(&text)
    }

    /// Public key for `device_id`, if enrolled.
    pub fn get(&self, device_id: &str) -> Option<&[u8; PUBLIC_KEY_LEN]> {
        self.keys.get(device_id)
    }

    /// Number of enrolled devices.
    pub fn len(&self) -> usize {
        self.keys.len()
    }

    /// True when no devices are enrolled.
    pub fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: &str = "d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a";

    #[test]
    fn parses_entries_and_comments() {
        let text = std::format!("# enrolled devices\n\ndev-1 {KEY}\n  dev_2   {KEY}  \n");
        let r = Registry::parse(&text).unwrap();
        assert_eq!(r.len(), 2);
        assert!(r.get("dev-1").is_some());
        assert!(r.get("missing").is_none());
    }

    #[test]
    fn rejects_bad_lines() {
        assert!(matches!(
            Registry::parse("dev-1"),
            Err(RegistryError::Line { line: 1, .. })
        ));
        assert!(matches!(
            Registry::parse("dev-1 abcd"),
            Err(RegistryError::Line { line: 1, .. })
        ));
        assert!(matches!(
            Registry::parse(&std::format!("bad/id {KEY}")),
            Err(RegistryError::Line { .. })
        ));
        let dup = std::format!("a {KEY}\na {KEY}");
        assert!(matches!(
            Registry::parse(&dup),
            Err(RegistryError::Duplicate { line: 2 })
        ));
    }
}
