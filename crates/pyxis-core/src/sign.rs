// Copyright (c) 2026 TPT Solutions
// SPDX-License-Identifier: MIT OR Apache-2.0
//! Ed25519 signing and verification for UTP payloads.
//!
//! Primitives come from `ed25519-dalek` (BSD-3-Clause). The `tpt-crypto`
//! crates named in the todo are not published on crates.io, so they cannot be
//! evaluated yet. Nothing here is hand-rolled. Verification is strict
//! (`verify_strict`), which rejects non-canonical and small-order encodings.

use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};

/// Secret seed length.
pub const SECRET_KEY_LEN: usize = 32;
/// Public key length.
pub const PUBLIC_KEY_LEN: usize = 32;
/// Signature length.
pub const SIGNATURE_LEN: usize = 64;

/// Derive the public key for a 32-byte secret seed.
pub fn public_key(secret: &[u8; SECRET_KEY_LEN]) -> [u8; PUBLIC_KEY_LEN] {
    SigningKey::from_bytes(secret).verifying_key().to_bytes()
}

/// Sign `msg` with the secret seed.
pub fn sign(secret: &[u8; SECRET_KEY_LEN], msg: &[u8]) -> [u8; SIGNATURE_LEN] {
    SigningKey::from_bytes(secret).sign(msg).to_bytes()
}

/// Verify a signature. Returns `false` for malformed keys as well as bad signatures.
pub fn verify(public: &[u8; PUBLIC_KEY_LEN], msg: &[u8], sig: &[u8; SIGNATURE_LEN]) -> bool {
    match VerifyingKey::from_bytes(public) {
        Ok(vk) => vk.verify_strict(msg, &Signature::from_bytes(sig)).is_ok(),
        Err(_) => false,
    }
}

/// Decode a hex string of exactly `2 * N` characters (either case) into `N` bytes.
pub fn hex_decode<const N: usize>(s: &str) -> Option<[u8; N]> {
    if s.len() != 2 * N {
        return None;
    }
    let mut out = [0u8; N];
    let b = s.as_bytes();
    for (i, slot) in out.iter_mut().enumerate() {
        let hi = nibble(b[2 * i])?;
        let lo = nibble(b[2 * i + 1])?;
        *slot = (hi << 4) | lo;
    }
    Some(out)
}

fn nibble(c: u8) -> Option<u8> {
    match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        b'A'..=b'F' => Some(c - b'A' + 10),
        _ => None,
    }
}

/// Encode bytes as lowercase hex into `out`. Returns the number of characters written,
/// or `None` if `out` is too small.
pub fn hex_encode(bytes: &[u8], out: &mut [u8]) -> Option<usize> {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    if out.len() < bytes.len() * 2 {
        return None;
    }
    for (i, &b) in bytes.iter().enumerate() {
        out[2 * i] = DIGITS[(b >> 4) as usize];
        out[2 * i + 1] = DIGITS[(b & 0x0F) as usize];
    }
    Some(bytes.len() * 2)
}

#[cfg(test)]
mod tests {
    use super::*;

    // RFC 8032 section 7.1, test 1 (empty message).
    const SECRET: &str = "9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60";
    const PUBLIC: &str = "d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a";
    const SIG: &str = "e5564300c360ac729086e2cc806e828a84877f1eb8e5d974d873e065224901555fb8821590a33bacc61e39701cf9b46bd25bf5f0595bbe24655141438e7a100b";

    #[test]
    fn rfc8032_vector() {
        let secret: [u8; 32] = hex_decode(SECRET).unwrap();
        let public: [u8; 32] = hex_decode(PUBLIC).unwrap();
        let sig: [u8; 64] = hex_decode(SIG).unwrap();
        assert_eq!(public_key(&secret), public);
        assert_eq!(sign(&secret, b""), sig);
        assert!(verify(&public, b"", &sig));
        assert!(!verify(&public, b"x", &sig));
    }

    #[test]
    fn tampered_signature_is_rejected() {
        let secret = [7u8; 32];
        let public = public_key(&secret);
        let mut sig = sign(&secret, b"payload");
        assert!(verify(&public, b"payload", &sig));
        sig[10] ^= 0x40;
        assert!(!verify(&public, b"payload", &sig));
    }

    #[test]
    fn hex_round_trip() {
        let bytes = [0x00, 0x7f, 0xff, 0x10];
        let mut out = [0u8; 8];
        let n = hex_encode(&bytes, &mut out).unwrap();
        assert_eq!(&out[..n], b"007fff10");
        assert_eq!(hex_decode::<4>("007FFF10"), Some(bytes));
        assert_eq!(hex_decode::<4>("007fff1"), None);
        assert_eq!(hex_decode::<2>("zz00"), None);
    }
}
