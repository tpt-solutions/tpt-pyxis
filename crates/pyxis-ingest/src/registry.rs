// Copyright (c) 2026 TPT Solutions
// SPDX-License-Identifier: MIT OR Apache-2.0
//! Enrolled-device key registry, with rotation and revocation.
//!
//! Phase 0 storage is a plain text file, loaded once at start-up:
//!
//! ```text
//! # device_id              ed25519 public key (64 hex chars)  [revoked]
//! a1b2c3d4-0000-4000-8000-00000000abcd  d75a98...511a
//! a1b2c3d4-0000-4000-8000-00000000abcd  9f2b10...03c4  revoked
//! ```
//!
//! * A device may have several keys. Adding a line with a new key rotates the device.
//! * A key marked `revoked` no longer authenticates the device. A message signed only by a revoked
//!   key is rejected as `REVOKED`, not as a bad signature, so operators can see it.
//! * Blank lines and `#` comments are ignored. The same key listed twice for one device is an error.
//!
//! A database-backed registry replaces this when enrolment moves to a service (see docs/decisions).

use pyxis_core::sign::{hex_decode, PUBLIC_KEY_LEN};
use pyxis_core::utp::MAX_DEVICE_ID_LEN;
use std::collections::HashMap;
use std::fmt;
use std::path::Path;

/// One public key for a device.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyEntry {
    /// Ed25519 public key.
    pub key: [u8; PUBLIC_KEY_LEN],
    /// True when the key has been revoked.
    pub revoked: bool,
}

#[cfg(unix)]
fn check_not_writable_by_others(path: &Path) -> Result<(), RegistryError> {
    use std::os::unix::fs::PermissionsExt;
    let mode = std::fs::metadata(path)
        .map_err(RegistryError::Io)?
        .permissions()
        .mode();
    if mode & 0o022 != 0 {
        return Err(RegistryError::Writable);
    }
    Ok(())
}

#[cfg(not(unix))]
fn check_not_writable_by_others(_path: &Path) -> Result<(), RegistryError> {
    Ok(())
}

/// Map from device id to its keys.
#[derive(Debug, Default, Clone)]
pub struct Registry {
    keys: HashMap<std::string::String, Vec<KeyEntry>>,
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
    /// The same key is listed twice for one device.
    Duplicate {
        /// 1-based line number of the second occurrence.
        line: usize,
    },
    /// The file is writable by group or other users, so anyone on the host could enrol a device (S8).
    Writable,
}

impl fmt::Display for RegistryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RegistryError::Io(e) => write!(f, "cannot read registry: {e}"),
            RegistryError::Line { line, problem } => write!(f, "registry line {line}: {problem}"),
            RegistryError::Duplicate { line } => {
                write!(f, "registry line {line}: duplicate key for device")
            }
            RegistryError::Writable => write!(
                f,
                "registry file is writable by group or other users; make it owner-writable only (chmod 644 or stricter)"
            ),
        }
    }
}

impl std::error::Error for RegistryError {}

impl Registry {
    /// Parse registry text.
    pub fn parse(text: &str) -> Result<Registry, RegistryError> {
        let mut keys: HashMap<std::string::String, Vec<KeyEntry>> = HashMap::new();
        for (i, raw) in text.lines().enumerate() {
            let line_no = i + 1;
            let line = raw.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let fields: Vec<&str> = line.split_whitespace().collect();
            let (id, key_hex, revoked) = match fields.as_slice() {
                [id, k] => (*id, *k, false),
                [id, k, "revoked"] => (*id, *k, true),
                _ => {
                    return Err(RegistryError::Line {
                        line: line_no,
                        problem: "expected device id, key, optional 'revoked'",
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
            let entries = keys.entry(id.to_string()).or_default();
            if entries.iter().any(|e| e.key == key) {
                return Err(RegistryError::Duplicate { line: line_no });
            }
            entries.push(KeyEntry { key, revoked });
        }
        Ok(Registry { keys })
    }

    /// Load and parse a registry file.
    ///
    /// On Unix, refuses a file that group or other users can write (S8): such a file lets any
    /// local user enrol a device. On Windows the check is not made; rely on NTFS permissions.
    pub fn load(path: &Path) -> Result<Registry, RegistryError> {
        check_not_writable_by_others(path)?;
        let text = std::fs::read_to_string(path).map_err(RegistryError::Io)?;
        Registry::parse(&text)
    }

    /// All keys for `device_id` (active and revoked), if the device is enrolled.
    pub fn keys_for(&self, device_id: &str) -> Option<&[KeyEntry]> {
        self.keys.get(device_id).map(Vec::as_slice)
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
    const KEY2: &str = "9f2b10c4e7a1d8b3f0c6e9a2d5b8f1c4e7a0d3b6f9c2e5a8d1b4f7c0e3a6d9b2";

    #[test]
    fn parses_entries_and_comments() {
        let text = format!("# enrolled devices\n\ndev-1 {KEY}\n  dev_2   {KEY}  \n");
        let r = Registry::parse(&text).unwrap();
        assert_eq!(r.len(), 2);
        assert_eq!(r.keys_for("dev-1").unwrap().len(), 1);
        assert!(r.keys_for("missing").is_none());
    }

    #[test]
    fn rotation_keeps_old_key_and_revocation_is_recorded() {
        let text = format!("dev-1 {KEY} revoked\ndev-1 {KEY2}\n");
        let r = Registry::parse(&text).unwrap();
        let keys = r.keys_for("dev-1").unwrap();
        assert_eq!(keys.len(), 2);
        assert!(keys[0].revoked && !keys[1].revoked);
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
            Registry::parse(&format!("dev-1 {KEY} retired")),
            Err(RegistryError::Line { .. })
        ));
        assert!(matches!(
            Registry::parse(&format!("bad/id {KEY}")),
            Err(RegistryError::Line { .. })
        ));
        let dup = format!("a {KEY}\na {KEY}");
        assert!(matches!(
            Registry::parse(&dup),
            Err(RegistryError::Duplicate { line: 2 })
        ));
    }

    #[cfg(unix)]
    #[test]
    fn refuses_a_registry_file_writable_by_others() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(std::format!("pyxis-reg-perm-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("devices.txt");
        std::fs::write(&path, "").unwrap();
        for (mode, ok) in [(0o600, true), (0o644, true), (0o664, false), (0o646, false)] {
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).unwrap();
            assert_eq!(Registry::load(&path).is_ok(), ok, "mode {mode:o}");
        }
        let _ = std::fs::remove_dir_all(dir);
    }
}
