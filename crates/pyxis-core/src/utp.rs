// Copyright (c) 2026 TPT Solutions
// SPDX-License-Identifier: MIT OR Apache-2.0
//! Unified Telemetry Protocol (UTP) JSON codec, Phase 0 wire format.
//!
//! Hand-written encoder and decoder for the fixed schema in spec section 4.
//!
//! **Canonical form.** [`encode`] always writes keys in the order defined by
//! the spec, with no whitespace, and numbers at fixed precision (see the
//! `DEC_*` constants). Signatures are computed over the canonical encoding
//! without the `signature` member. A verifier decodes a payload, re-encodes it
//! with `include_signature = false`, and checks the signature over those bytes.
//! The encoding is idempotent: decode(encode(x)) re-encodes to the same bytes.
//!
//! **Strictness.** The decoder rejects input longer than [`MAX_INPUT_LEN`],
//! unknown keys, duplicate keys, missing keys, string escapes, trailing data,
//! and non-canonical JSON numbers (for example `01`). It allocates nothing.

use libm::round;

/// Largest UTP document the decoder accepts, in bytes.
pub const MAX_INPUT_LEN: usize = 4096;
/// Longest accepted `device_id`.
pub const MAX_DEVICE_ID_LEN: usize = 64;
/// Length of the hex-encoded Ed25519 signature (64 bytes).
pub const SIGNATURE_HEX_LEN: usize = 128;

/// Decimal places for latitude and longitude (about 1 cm).
pub const DEC_COORD: u32 = 7;
/// Decimal places for altitude and HDOP.
pub const DEC_ALT: u32 = 2;
/// Decimal places for speed and acceleration.
pub const DEC_KINEMATIC: u32 = 3;
/// Decimal places for heading.
pub const DEC_HEADING: u32 = 2;
/// Decimal places for the spoofing risk score.
pub const DEC_SCORE: u32 = 3;

/// Source of a telemetry payload.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeviceType {
    /// iOS mobile SDK.
    MobileIos,
    /// Android mobile SDK. Not in the original spec list; added in Phase 0 (see docs/decisions).
    MobileAndroid,
    /// ESP32 hardware tracker.
    Esp32Tracker,
}

impl DeviceType {
    /// Wire string.
    pub fn as_str(self) -> &'static str {
        match self {
            DeviceType::MobileIos => "mobile_ios",
            DeviceType::MobileAndroid => "mobile_android",
            DeviceType::Esp32Tracker => "esp32_tracker",
        }
    }

    fn parse(s: &str) -> Option<Self> {
        match s {
            "mobile_ios" => Some(DeviceType::MobileIos),
            "mobile_android" => Some(DeviceType::MobileAndroid),
            "esp32_tracker" => Some(DeviceType::Esp32Tracker),
            _ => None,
        }
    }
}

/// `position` object.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Position {
    /// Latitude, decimal degrees.
    pub lat: f64,
    /// Longitude, decimal degrees.
    pub lon: f64,
    /// Altitude, metres.
    pub alt_m: f64,
    /// Horizontal dilution of precision.
    pub hdop: f64,
}

/// `kinematics` object.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Kinematics {
    /// Speed over ground, m/s.
    pub speed_ms: f64,
    /// Heading, degrees true.
    pub heading_deg: f64,
    /// Acceleration, m/s².
    pub accel_ms2: f64,
}

/// `validation` object.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Validation {
    /// Device-side QF_LRA result. The ingest service recomputes this.
    pub qf_lra_passed: bool,
    /// Spoofing risk in [0, 1].
    pub spoofing_risk_score: f64,
}

/// A UTP document. String fields borrow from the input when decoded.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Utp<'a> {
    /// UUID or MAC address of the device.
    pub device_id: &'a str,
    /// Source type.
    pub device_type: DeviceType,
    /// UTC timestamp, milliseconds since the Unix epoch.
    pub timestamp_utc: i64,
    /// Position.
    pub position: Position,
    /// Kinematics.
    pub kinematics: Kinematics,
    /// Validation block.
    pub validation: Validation,
    /// Lowercase hex Ed25519 signature (128 characters).
    pub signature: &'a str,
}

/// Encode or decode error.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UtpError {
    /// The output buffer is too small.
    BufferFull,
    /// A float is NaN or infinite, or too large for the fixed-point format.
    NonFinite,
    /// `device_id` is empty, too long, or has characters outside `[A-Za-z0-9_:-]`.
    InvalidDeviceId,
    /// Signature is not 128 lowercase hex characters.
    InvalidSignature,
    /// Input exceeds [`MAX_INPUT_LEN`].
    InputTooLong,
    /// Malformed JSON at the given byte offset.
    Syntax(usize),
    /// A key not defined by the schema.
    UnknownKey,
    /// The same key appears twice in one object.
    DuplicateKey,
    /// A required key is absent.
    MissingKey(&'static str),
    /// A value has the wrong type or is out of its allowed set.
    BadValue(&'static str),
    /// Non-whitespace data after the closing brace.
    TrailingData,
}

fn valid_device_id(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= MAX_DEVICE_ID_LEN
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_' || b == b':')
}

fn valid_signature(s: &str) -> bool {
    s.len() == SIGNATURE_HEX_LEN && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

struct Writer<'a> {
    buf: &'a mut [u8],
    pos: usize,
}

impl Writer<'_> {
    fn raw(&mut self, bytes: &[u8]) -> Result<(), UtpError> {
        let end = self
            .pos
            .checked_add(bytes.len())
            .ok_or(UtpError::BufferFull)?;
        if end > self.buf.len() {
            return Err(UtpError::BufferFull);
        }
        self.buf[self.pos..end].copy_from_slice(bytes);
        self.pos = end;
        Ok(())
    }

    fn key(&mut self, name: &str) -> Result<(), UtpError> {
        self.raw(b"\"")?;
        self.raw(name.as_bytes())?;
        self.raw(b"\":")
    }

    fn string(&mut self, s: &str) -> Result<(), UtpError> {
        self.raw(b"\"")?;
        self.raw(s.as_bytes())?;
        self.raw(b"\"")
    }

    fn int(&mut self, v: i64) -> Result<(), UtpError> {
        let mut digits = [0u8; 20];
        let mut n = v.unsigned_abs();
        let mut i = digits.len();
        loop {
            i -= 1;
            digits[i] = b'0' + (n % 10) as u8;
            n /= 10;
            if n == 0 {
                break;
            }
        }
        if v < 0 {
            self.raw(b"-")?;
        }
        self.raw(&digits[i..])
    }

    fn fixed(&mut self, v: f64, decimals: u32) -> Result<(), UtpError> {
        if !v.is_finite() {
            return Err(UtpError::NonFinite);
        }
        let mut scale: u64 = 1;
        for _ in 0..decimals {
            scale *= 10;
        }
        let scaled = round(v.abs() * scale as f64);
        if scaled >= 9.0e18 {
            return Err(UtpError::NonFinite);
        }
        let n = scaled as u64;
        if v < 0.0 && n != 0 {
            self.raw(b"-")?;
        }
        let int_part = n / scale;
        let frac = n % scale;
        let mut digits = [0u8; 20];
        let mut i = digits.len();
        let mut m = int_part;
        loop {
            i -= 1;
            digits[i] = b'0' + (m % 10) as u8;
            m /= 10;
            if m == 0 {
                break;
            }
        }
        self.raw(&digits[i..])?;
        if decimals > 0 {
            self.raw(b".")?;
            let mut frac_digits = [b'0'; 9];
            let mut f = frac;
            for slot in frac_digits[..decimals as usize].iter_mut().rev() {
                *slot = b'0' + (f % 10) as u8;
                f /= 10;
            }
            self.raw(&frac_digits[..decimals as usize])?;
        }
        Ok(())
    }

    fn boolean(&mut self, v: bool) -> Result<(), UtpError> {
        self.raw(if v { &b"true"[..] } else { &b"false"[..] })
    }
}

/// Encode `u` in canonical form into `out`. Returns the number of bytes written.
///
/// With `include_signature = false` the output is the byte string a signature
/// covers. The `signature` member is then omitted entirely.
pub fn encode(u: &Utp<'_>, include_signature: bool, out: &mut [u8]) -> Result<usize, UtpError> {
    if !valid_device_id(u.device_id) {
        return Err(UtpError::InvalidDeviceId);
    }
    if include_signature && !valid_signature(u.signature) {
        return Err(UtpError::InvalidSignature);
    }
    let mut w = Writer { buf: out, pos: 0 };
    w.raw(b"{")?;
    w.key("device_id")?;
    w.string(u.device_id)?;
    w.raw(b",")?;
    w.key("device_type")?;
    w.string(u.device_type.as_str())?;
    w.raw(b",")?;
    w.key("timestamp_utc")?;
    w.int(u.timestamp_utc)?;
    w.raw(b",")?;
    w.key("position")?;
    w.raw(b"{")?;
    w.key("lat")?;
    w.fixed(u.position.lat, DEC_COORD)?;
    w.raw(b",")?;
    w.key("lon")?;
    w.fixed(u.position.lon, DEC_COORD)?;
    w.raw(b",")?;
    w.key("alt_m")?;
    w.fixed(u.position.alt_m, DEC_ALT)?;
    w.raw(b",")?;
    w.key("hdop")?;
    w.fixed(u.position.hdop, DEC_ALT)?;
    w.raw(b"},")?;
    w.key("kinematics")?;
    w.raw(b"{")?;
    w.key("speed_ms")?;
    w.fixed(u.kinematics.speed_ms, DEC_KINEMATIC)?;
    w.raw(b",")?;
    w.key("heading_deg")?;
    w.fixed(u.kinematics.heading_deg, DEC_HEADING)?;
    w.raw(b",")?;
    w.key("accel_ms2")?;
    w.fixed(u.kinematics.accel_ms2, DEC_KINEMATIC)?;
    w.raw(b"},")?;
    w.key("validation")?;
    w.raw(b"{")?;
    w.key("qf_lra_passed")?;
    w.boolean(u.validation.qf_lra_passed)?;
    w.raw(b",")?;
    w.key("spoofing_risk_score")?;
    w.fixed(u.validation.spoofing_risk_score, DEC_SCORE)?;
    w.raw(b"}")?;
    if include_signature {
        w.raw(b",")?;
        w.key("signature")?;
        w.string(u.signature)?;
    }
    w.raw(b"}")?;
    Ok(w.pos)
}

struct Parser<'a> {
    src: &'a str,
    pos: usize,
}

impl<'a> Parser<'a> {
    fn bytes(&self) -> &'a [u8] {
        self.src.as_bytes()
    }

    fn ws(&mut self) {
        while let Some(b' ' | b'\t' | b'\r' | b'\n') = self.bytes().get(self.pos) {
            self.pos += 1;
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes().get(self.pos).copied()
    }

    fn next_byte(&mut self) -> Result<u8, UtpError> {
        let b = self.peek().ok_or(UtpError::Syntax(self.pos))?;
        self.pos += 1;
        Ok(b)
    }

    fn expect(&mut self, want: u8) -> Result<(), UtpError> {
        if self.next_byte()? == want {
            Ok(())
        } else {
            Err(UtpError::Syntax(self.pos - 1))
        }
    }

    fn string(&mut self) -> Result<&'a str, UtpError> {
        self.expect(b'"')?;
        let start = self.pos;
        loop {
            let b = self.next_byte()?;
            match b {
                b'"' => break,
                b'\\' => return Err(UtpError::BadValue("escape")),
                0..=0x1F => return Err(UtpError::Syntax(self.pos - 1)),
                _ => {}
            }
        }
        // Quote positions are ASCII, so the slice is on char boundaries.
        Ok(&self.src[start..self.pos - 1])
    }

    fn digits(&mut self) -> Result<usize, UtpError> {
        let start = self.pos;
        while let Some(b'0'..=b'9') = self.peek() {
            self.pos += 1;
        }
        if self.pos == start {
            Err(UtpError::Syntax(self.pos))
        } else {
            Ok(self.pos - start)
        }
    }

    /// Scan a JSON number per RFC 8259 and return its text.
    fn number(&mut self) -> Result<&'a str, UtpError> {
        let start = self.pos;
        if self.peek() == Some(b'-') {
            self.pos += 1;
        }
        match self.peek() {
            Some(b'0') => self.pos += 1,
            Some(b'1'..=b'9') => {
                self.digits()?;
            }
            _ => return Err(UtpError::Syntax(self.pos)),
        }
        if self.peek() == Some(b'.') {
            self.pos += 1;
            self.digits()?;
        }
        if let Some(b'e' | b'E') = self.peek() {
            self.pos += 1;
            if let Some(b'+' | b'-') = self.peek() {
                self.pos += 1;
            }
            self.digits()?;
        }
        Ok(&self.src[start..self.pos])
    }

    fn float(&mut self) -> Result<f64, UtpError> {
        let text = self.number()?;
        text.parse::<f64>()
            .map_err(|_| UtpError::BadValue("number"))
    }

    fn integer(&mut self) -> Result<i64, UtpError> {
        let text = self.number()?;
        if text.bytes().any(|b| matches!(b, b'.' | b'e' | b'E')) {
            return Err(UtpError::BadValue("integer"));
        }
        text.parse::<i64>()
            .map_err(|_| UtpError::BadValue("integer"))
    }

    fn boolean(&mut self) -> Result<bool, UtpError> {
        let rest = &self.src[self.pos..];
        if rest.starts_with("true") {
            self.pos += 4;
            Ok(true)
        } else if rest.starts_with("false") {
            self.pos += 5;
            Ok(false)
        } else {
            Err(UtpError::BadValue("boolean"))
        }
    }
}

/// Parse a `{ key: value, ... }` object, calling `f` for each member.
/// `f` receives the parser positioned at the value, and the key.
fn members<'a, F>(p: &mut Parser<'a>, mut f: F) -> Result<(), UtpError>
where
    F: FnMut(&mut Parser<'a>, &'a str) -> Result<(), UtpError>,
{
    p.ws();
    p.expect(b'{')?;
    p.ws();
    if p.peek() == Some(b'}') {
        p.pos += 1;
        return Ok(());
    }
    loop {
        p.ws();
        let key = p.string()?;
        p.ws();
        p.expect(b':')?;
        p.ws();
        f(p, key)?;
        p.ws();
        match p.next_byte()? {
            b',' => continue,
            b'}' => return Ok(()),
            _ => return Err(UtpError::Syntax(p.pos - 1)),
        }
    }
}

fn set<T>(slot: &mut Option<T>, value: T) -> Result<(), UtpError> {
    if slot.is_some() {
        return Err(UtpError::DuplicateKey);
    }
    *slot = Some(value);
    Ok(())
}

fn require<T>(slot: Option<T>, name: &'static str) -> Result<T, UtpError> {
    slot.ok_or(UtpError::MissingKey(name))
}

/// Decode a UTP document. Strict: see the module documentation.
pub fn decode(input: &str) -> Result<Utp<'_>, UtpError> {
    if input.len() > MAX_INPUT_LEN {
        return Err(UtpError::InputTooLong);
    }
    let mut p = Parser { src: input, pos: 0 };

    let mut device_id = None;
    let mut device_type = None;
    let mut timestamp = None;
    let mut position = None;
    let mut kinematics = None;
    let mut validation = None;
    let mut signature = None;

    members(&mut p, |p, key| match key {
        "device_id" => set(&mut device_id, p.string()?),
        "device_type" => {
            let s = p.string()?;
            let t = DeviceType::parse(s).ok_or(UtpError::BadValue("device_type"))?;
            set(&mut device_type, t)
        }
        "timestamp_utc" => set(&mut timestamp, p.integer()?),
        "position" => {
            let (mut lat, mut lon, mut alt, mut hdop) = (None, None, None, None);
            members(p, |p, k| match k {
                "lat" => set(&mut lat, p.float()?),
                "lon" => set(&mut lon, p.float()?),
                "alt_m" => set(&mut alt, p.float()?),
                "hdop" => set(&mut hdop, p.float()?),
                _ => Err(UtpError::UnknownKey),
            })?;
            let pos = Position {
                lat: require(lat, "position.lat")?,
                lon: require(lon, "position.lon")?,
                alt_m: require(alt, "position.alt_m")?,
                hdop: require(hdop, "position.hdop")?,
            };
            set(&mut position, pos)
        }
        "kinematics" => {
            let (mut speed, mut heading, mut accel) = (None, None, None);
            members(p, |p, k| match k {
                "speed_ms" => set(&mut speed, p.float()?),
                "heading_deg" => set(&mut heading, p.float()?),
                "accel_ms2" => set(&mut accel, p.float()?),
                _ => Err(UtpError::UnknownKey),
            })?;
            let kin = Kinematics {
                speed_ms: require(speed, "kinematics.speed_ms")?,
                heading_deg: require(heading, "kinematics.heading_deg")?,
                accel_ms2: require(accel, "kinematics.accel_ms2")?,
            };
            set(&mut kinematics, kin)
        }
        "validation" => {
            let (mut passed, mut score) = (None, None);
            members(p, |p, k| match k {
                "qf_lra_passed" => set(&mut passed, p.boolean()?),
                "spoofing_risk_score" => set(&mut score, p.float()?),
                _ => Err(UtpError::UnknownKey),
            })?;
            let val = Validation {
                qf_lra_passed: require(passed, "validation.qf_lra_passed")?,
                spoofing_risk_score: require(score, "validation.spoofing_risk_score")?,
            };
            set(&mut validation, val)
        }
        "signature" => set(&mut signature, p.string()?),
        _ => Err(UtpError::UnknownKey),
    })?;

    p.ws();
    if p.pos != input.len() {
        return Err(UtpError::TrailingData);
    }

    let device_id = require(device_id, "device_id")?;
    if !valid_device_id(device_id) {
        return Err(UtpError::InvalidDeviceId);
    }
    let signature = require(signature, "signature")?;
    if !valid_signature(signature) {
        return Err(UtpError::InvalidSignature);
    }
    Ok(Utp {
        device_id,
        device_type: require(device_type, "device_type")?,
        timestamp_utc: require(timestamp, "timestamp_utc")?,
        position: require(position, "position")?,
        kinematics: require(kinematics, "kinematics")?,
        validation: require(validation, "validation")?,
        signature,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIG: &str = "a12e5a5dfded798983a1210ca87ba3b71044e2e5e9c31bf83ecbac170d8629edbadf699b919b06377cb0a776fe0be41c0602941098bba82a44a460d232ad0c1a";

    fn sample() -> Utp<'static> {
        Utp {
            device_id: "a1b2c3d4-0000-4000-8000-00000000abcd",
            device_type: DeviceType::MobileIos,
            timestamp_utc: 1_702_648_200_123,
            position: Position {
                lat: -36.8485,
                lon: 174.7633,
                alt_m: 12.4,
                hdop: 1.2,
            },
            kinematics: Kinematics {
                speed_ms: 14.5,
                heading_deg: 270.1,
                accel_ms2: 0.8,
            },
            validation: Validation {
                qf_lra_passed: true,
                spoofing_risk_score: 0.02,
            },
            signature: SIG,
        }
    }

    fn encode_to_string(u: &Utp<'_>, sig: bool) -> std::string::String {
        let mut buf = [0u8; MAX_INPUT_LEN];
        let n = encode(u, sig, &mut buf).unwrap();
        std::string::String::from_utf8(buf[..n].to_vec()).unwrap()
    }

    #[test]
    fn canonical_text_matches_spec_layout() {
        let text = encode_to_string(&sample(), false);
        assert_eq!(
            text,
            "{\"device_id\":\"a1b2c3d4-0000-4000-8000-00000000abcd\",\"device_type\":\"mobile_ios\",\
             \"timestamp_utc\":1702648200123,\"position\":{\"lat\":-36.8485000,\"lon\":174.7633000,\
             \"alt_m\":12.40,\"hdop\":1.20},\"kinematics\":{\"speed_ms\":14.500,\"heading_deg\":270.10,\
             \"accel_ms2\":0.800},\"validation\":{\"qf_lra_passed\":true,\"spoofing_risk_score\":0.020}}"
        );
    }

    #[test]
    fn decode_then_reencode_is_byte_identical() {
        let signed = encode_to_string(&sample(), true);
        let parsed = decode(&signed).unwrap();
        assert_eq!(parsed.device_type, DeviceType::MobileIos);
        assert_eq!(parsed.timestamp_utc, 1_702_648_200_123);
        assert_eq!(parsed.signature, SIG);
        // Verifier path: re-encode without the signature and compare with the signed text.
        let unsigned = encode_to_string(&parsed, false);
        let without_sig = signed.replace(&std::format!(",\"signature\":\"{SIG}\""), "");
        assert_eq!(unsigned, without_sig);
    }

    #[test]
    fn accepts_whitespace_and_key_reordering() {
        let text = std::format!(
            " {{ \"signature\" : \"{SIG}\", \"validation\": {{\"spoofing_risk_score\": 0.5, \"qf_lra_passed\": false}},\
             \"kinematics\":{{\"accel_ms2\":0,\"heading_deg\":1,\"speed_ms\":2}},\
             \"position\":{{\"hdop\":1,\"alt_m\":2,\"lon\":3,\"lat\":4}},\
             \"timestamp_utc\":-5,\"device_type\":\"esp32_tracker\",\"device_id\":\"dev_1:2\"}} \n"
        );
        let u = decode(&text).unwrap();
        assert_eq!(u.device_type, DeviceType::Esp32Tracker);
        assert_eq!(u.timestamp_utc, -5);
        assert!(!u.validation.qf_lra_passed);
    }

    #[test]
    fn rejects_unknown_and_duplicate_and_missing_keys() {
        let good = encode_to_string(&sample(), true);
        let unknown = good.replacen("\"hdop\"", "\"hdop2\"", 1);
        assert_eq!(decode(&unknown), Err(UtpError::UnknownKey));
        let dup = good.replacen("\"alt_m\":12.40,", "\"alt_m\":12.40,\"alt_m\":1,", 1);
        assert_eq!(decode(&dup), Err(UtpError::DuplicateKey));
        let missing = good.replacen("\"lat\":-36.8485000,", "", 1);
        assert_eq!(decode(&missing), Err(UtpError::MissingKey("position.lat")));
    }

    #[test]
    fn rejects_bad_syntax_and_values() {
        let good = encode_to_string(&sample(), true);
        assert!(matches!(
            decode(&std::format!("{good} x")),
            Err(UtpError::TrailingData)
        ));
        assert!(matches!(
            decode(&good[..good.len() - 1]),
            Err(UtpError::Syntax(_))
        ));
        assert!(matches!(
            decode(&good.replace("mobile_ios", "unknown_device")),
            Err(UtpError::BadValue("device_type"))
        ));
        assert!(matches!(
            decode(&good.replace("\"timestamp_utc\":1702648200123", "\"timestamp_utc\":1.5")),
            Err(UtpError::BadValue("integer"))
        ));
        assert!(matches!(
            decode(&good.replace("\"lat\":-36.8485000", "\"lat\":01.5")),
            Err(UtpError::Syntax(_))
        ));
        assert!(matches!(
            decode(&good.replace("a1b2c3d4-0000-4000-8000-00000000abcd", "a\\u0041")),
            Err(UtpError::BadValue("escape"))
        ));
    }

    #[test]
    fn rejects_oversized_input() {
        let big = std::format!("{{\"device_id\":\"{}\"}}", "a".repeat(MAX_INPUT_LEN));
        assert_eq!(decode(&big), Err(UtpError::InputTooLong));
    }

    #[test]
    fn rejects_bad_signature_and_device_id() {
        let mut u = sample();
        u.signature = "XYZ";
        let mut buf = [0u8; MAX_INPUT_LEN];
        assert_eq!(encode(&u, true, &mut buf), Err(UtpError::InvalidSignature));
        assert!(
            encode(&u, false, &mut buf).is_ok(),
            "unsigned encode ignores signature"
        );
        let mut v = sample();
        v.device_id = "bad id";
        assert_eq!(encode(&v, false, &mut buf), Err(UtpError::InvalidDeviceId));
    }

    #[test]
    fn encode_reports_small_buffer() {
        let mut buf = [0u8; 16];
        assert_eq!(encode(&sample(), true, &mut buf), Err(UtpError::BufferFull));
    }

    #[test]
    fn non_finite_values_are_rejected() {
        let mut u = sample();
        u.position.lat = f64::NAN;
        let mut buf = [0u8; MAX_INPUT_LEN];
        assert_eq!(encode(&u, false, &mut buf), Err(UtpError::NonFinite));
    }

    #[test]
    fn negative_zero_and_rounding_are_canonical() {
        let mut u = sample();
        u.kinematics.accel_ms2 = -0.0001; // rounds to zero at 3 places
        u.position.alt_m = -12.349; // rounds to -12.35
        let text = encode_to_string(&u, false);
        assert!(text.contains("\"accel_ms2\":0.000"), "{text}");
        assert!(text.contains("\"alt_m\":-12.35"), "{text}");
    }

    #[test]
    fn property_round_trip_is_canonical() {
        use pyxis_testkit::{assert_check, Rng};
        assert_check(
            0xC0FFEE,
            300,
            |r: &mut Rng| {
                (
                    (
                        r.range_i64(-900_000_000, 900_000_000), // lat in 1e-7 units
                        r.range_i64(-1_800_000_000, 1_800_000_000),
                    ),
                    r.range_i64(-50_000, 900_000),
                )
            },
            |&((lat, lon), alt)| {
                let mut u = sample();
                u.position.lat = lat as f64 / 1e7;
                u.position.lon = lon as f64 / 1e7;
                u.position.alt_m = alt as f64 / 100.0;
                let mut buf = [0u8; MAX_INPUT_LEN];
                let n = encode(&u, true, &mut buf).unwrap();
                let text = match core::str::from_utf8(&buf[..n]) {
                    Ok(t) => t,
                    Err(_) => return false,
                };
                match decode(text) {
                    Ok(d) => {
                        let mut buf2 = [0u8; MAX_INPUT_LEN];
                        let m = encode(&d, true, &mut buf2).unwrap();
                        buf2[..m] == buf[..n]
                    }
                    Err(_) => false,
                }
            },
        );
    }
}
