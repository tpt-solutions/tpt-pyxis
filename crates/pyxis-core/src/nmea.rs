// Copyright (c) 2026 TPT Solutions
// SPDX-License-Identifier: MIT OR Apache-2.0
//! NMEA 0183 parser for GGA, RMC, VTG and GSA sentences, with checksum validation.
//!
//! Hand-written, allocation-free. Fields are borrowed from the input line.

/// Knots to metres per second.
pub const KNOTS_TO_MS: f64 = 0.514_444;

/// Maximum number of comma-separated fields accepted in one sentence.
const MAX_FIELDS: usize = 24;

/// Parse error.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NmeaError {
    /// Line does not begin with `$`.
    MissingStart,
    /// No `*hh` checksum suffix.
    MissingChecksum,
    /// Checksum suffix is not two hex digits, or does not match the body.
    BadChecksum,
    /// More fields than [`MAX_FIELDS`].
    TooManyFields,
    /// A field could not be parsed. The name identifies the field.
    BadField(&'static str),
}

/// Parsed GGA (fix data).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Gga {
    /// Seconds since UTC midnight.
    pub time_s: Option<f64>,
    /// Latitude, decimal degrees (south negative).
    pub lat: Option<f64>,
    /// Longitude, decimal degrees (west negative).
    pub lon: Option<f64>,
    /// 0 = no fix, 1 = GPS, 2 = DGPS, and so on.
    pub fix_quality: u8,
    /// Satellites in use.
    pub satellites: u8,
    /// Horizontal dilution of precision.
    pub hdop: Option<f64>,
    /// Altitude above mean sea level, metres.
    pub altitude_m: Option<f64>,
    /// Geoid separation, metres.
    pub geoid_sep_m: Option<f64>,
}

/// Parsed RMC (recommended minimum).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rmc {
    /// Seconds since UTC midnight.
    pub time_s: Option<f64>,
    /// True when the status field is `A` (valid).
    pub valid: bool,
    /// Latitude, decimal degrees.
    pub lat: Option<f64>,
    /// Longitude, decimal degrees.
    pub lon: Option<f64>,
    /// Speed over ground, metres per second.
    pub speed_ms: Option<f64>,
    /// Course over ground, degrees true.
    pub course_deg: Option<f64>,
    /// (year, month, day). Two-digit years pivot at 80 (80-99 is 19xx, 00-79 is 20xx).
    pub date: Option<(u16, u8, u8)>,
}

/// Parsed VTG (course and speed over ground).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Vtg {
    /// Course over ground, degrees true.
    pub course_true_deg: Option<f64>,
    /// Speed over ground, metres per second.
    pub speed_ms: Option<f64>,
}

/// Parsed GSA (DOP and active satellites).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Gsa {
    /// 1 = no fix, 2 = 2D, 3 = 3D.
    pub fix_type: u8,
    /// Position dilution of precision.
    pub pdop: Option<f64>,
    /// Horizontal dilution of precision.
    pub hdop: Option<f64>,
    /// Vertical dilution of precision.
    pub vdop: Option<f64>,
}

/// A parsed sentence. Sentence types other than the four above are reported as `Other`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Sentence<'a> {
    /// GGA.
    Gga(Gga),
    /// RMC.
    Rmc(Rmc),
    /// VTG.
    Vtg(Vtg),
    /// GSA.
    Gsa(Gsa),
    /// Any other sentence type, with its three-letter code.
    Other(&'a str),
}

/// XOR of all bytes between `$` and `*`.
pub fn checksum(body: &str) -> u8 {
    body.bytes().fold(0u8, |acc, b| acc ^ b)
}

/// Parse one NMEA line (with or without trailing CR/LF). The checksum is required.
pub fn parse(line: &str) -> Result<Sentence<'_>, NmeaError> {
    let line = line.trim_end_matches(['\r', '\n']);
    let rest = line.strip_prefix('$').ok_or(NmeaError::MissingStart)?;
    let star = rest.rfind('*').ok_or(NmeaError::MissingChecksum)?;
    let body = &rest[..star];
    let given = &rest[star + 1..];
    if given.len() != 2 {
        return Err(NmeaError::BadChecksum);
    }
    let given = u8::from_str_radix(given, 16).map_err(|_| NmeaError::BadChecksum)?;
    if checksum(body) != given {
        return Err(NmeaError::BadChecksum);
    }

    let mut fields: [&str; MAX_FIELDS] = [""; MAX_FIELDS];
    let mut n = 0usize;
    for f in body.split(',') {
        if n == MAX_FIELDS {
            return Err(NmeaError::TooManyFields);
        }
        fields[n] = f;
        n += 1;
    }
    let fields = &fields[..n];
    let address = fields[0];
    // Use get(): a multi-byte character at the cut would make a plain slice panic.
    let kind = address
        .len()
        .checked_sub(3)
        .and_then(|i| address.get(i..))
        .ok_or(NmeaError::BadField("address"))?;
    Ok(match kind {
        "GGA" => Sentence::Gga(parse_gga(fields)?),
        "RMC" => Sentence::Rmc(parse_rmc(fields)?),
        "VTG" => Sentence::Vtg(parse_vtg(fields)?),
        "GSA" => Sentence::Gsa(parse_gsa(fields)?),
        _ => Sentence::Other(kind),
    })
}

fn field<'a>(f: &[&'a str], i: usize) -> &'a str {
    f.get(i).copied().unwrap_or("")
}

fn opt_f64(s: &str, name: &'static str) -> Result<Option<f64>, NmeaError> {
    if s.is_empty() {
        return Ok(None);
    }
    s.parse::<f64>()
        .map(Some)
        .map_err(|_| NmeaError::BadField(name))
}

fn opt_u8(s: &str, name: &'static str) -> Result<u8, NmeaError> {
    if s.is_empty() {
        return Ok(0);
    }
    s.parse::<u8>().map_err(|_| NmeaError::BadField(name))
}

/// `hhmmss[.sss]` to seconds since midnight.
fn parse_time(s: &str) -> Result<Option<f64>, NmeaError> {
    if s.is_empty() {
        return Ok(None);
    }
    let h = s.get(0..2).and_then(|x| x.parse::<u32>().ok());
    let m = s.get(2..4).and_then(|x| x.parse::<u32>().ok());
    let sec = s.get(4..).and_then(|x| x.parse::<f64>().ok());
    match (h, m, sec) {
        (Some(h), Some(m), Some(sec)) if h < 24 && m < 60 && sec < 61.0 => {
            Ok(Some(h as f64 * 3600.0 + m as f64 * 60.0 + sec))
        }
        _ => Err(NmeaError::BadField("time")),
    }
}

/// `ddmm.mmmm` (lat) or `dddmm.mmmm` (lon) plus hemisphere to signed decimal degrees.
fn parse_coord(
    value: &str,
    hemi: &str,
    deg_digits: usize,
    name: &'static str,
) -> Result<Option<f64>, NmeaError> {
    if value.is_empty() {
        return Ok(None);
    }
    let deg = value
        .get(0..deg_digits)
        .and_then(|x| x.parse::<u32>().ok())
        .ok_or(NmeaError::BadField(name))?;
    let min = value
        .get(deg_digits..)
        .and_then(|x| x.parse::<f64>().ok())
        .ok_or(NmeaError::BadField(name))?;
    if min >= 60.0 {
        return Err(NmeaError::BadField(name));
    }
    let mut v = deg as f64 + min / 60.0;
    match hemi {
        "N" | "E" => {}
        "S" | "W" => v = -v,
        _ => return Err(NmeaError::BadField(name)),
    }
    Ok(Some(v))
}

fn parse_lat(value: &str, hemi: &str) -> Result<Option<f64>, NmeaError> {
    let v = parse_coord(value, hemi, 2, "lat")?;
    match v {
        Some(x) if x.abs() > 90.0 => Err(NmeaError::BadField("lat")),
        _ => Ok(v),
    }
}

fn parse_lon(value: &str, hemi: &str) -> Result<Option<f64>, NmeaError> {
    let v = parse_coord(value, hemi, 3, "lon")?;
    match v {
        Some(x) if x.abs() > 180.0 => Err(NmeaError::BadField("lon")),
        _ => Ok(v),
    }
}

fn parse_gga(f: &[&str]) -> Result<Gga, NmeaError> {
    Ok(Gga {
        time_s: parse_time(field(f, 1))?,
        lat: parse_lat(field(f, 2), field(f, 3))?,
        lon: parse_lon(field(f, 4), field(f, 5))?,
        fix_quality: opt_u8(field(f, 6), "fix_quality")?,
        satellites: opt_u8(field(f, 7), "satellites")?,
        hdop: opt_f64(field(f, 8), "hdop")?,
        altitude_m: opt_f64(field(f, 9), "altitude")?,
        geoid_sep_m: opt_f64(field(f, 11), "geoid_sep")?,
    })
}

fn parse_rmc(f: &[&str]) -> Result<Rmc, NmeaError> {
    let date = field(f, 9);
    let date = if date.is_empty() {
        None
    } else {
        let d = date.get(0..2).and_then(|x| x.parse::<u8>().ok());
        let m = date.get(2..4).and_then(|x| x.parse::<u8>().ok());
        let y = date.get(4..6).and_then(|x| x.parse::<u16>().ok());
        match (d, m, y) {
            (Some(d), Some(m), Some(y)) if (1..=31).contains(&d) && (1..=12).contains(&m) => {
                // Two-digit year pivot: 80..=99 is 19xx, 00..=79 is 20xx.
                let year = if y >= 80 { 1900 + y } else { 2000 + y };
                Some((year, m, d))
            }
            _ => return Err(NmeaError::BadField("date")),
        }
    };
    Ok(Rmc {
        time_s: parse_time(field(f, 1))?,
        valid: field(f, 2) == "A",
        lat: parse_lat(field(f, 3), field(f, 4))?,
        lon: parse_lon(field(f, 5), field(f, 6))?,
        speed_ms: opt_f64(field(f, 7), "speed")?.map(|k| k * KNOTS_TO_MS),
        course_deg: opt_f64(field(f, 8), "course")?,
        date,
    })
}

fn parse_vtg(f: &[&str]) -> Result<Vtg, NmeaError> {
    Ok(Vtg {
        course_true_deg: opt_f64(field(f, 1), "course")?,
        speed_ms: opt_f64(field(f, 5), "speed")?.map(|k| k * KNOTS_TO_MS),
    })
}

fn parse_gsa(f: &[&str]) -> Result<Gsa, NmeaError> {
    // Fields: 1 mode, 2 fix type, 3..=14 satellite ids, 15 PDOP, 16 HDOP, 17 VDOP.
    Ok(Gsa {
        fix_type: opt_u8(field(f, 2), "fix_type")?,
        pdop: opt_f64(field(f, 15), "pdop")?,
        hdop: opt_f64(field(f, 16), "hdop")?,
        vdop: opt_f64(field(f, 17), "vdop")?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const GGA: &str = "$GPGGA,123519,4807.038,N,01131.000,E,1,08,0.9,545.4,M,46.9,M,,*47";
    const RMC: &str = "$GPRMC,123519,A,4807.038,N,01131.000,E,022.4,084.4,230394,003.1,W*6A";
    const GSA: &str = "$GPGSA,A,3,04,05,,09,12,,,24,,,,,2.5,1.3,2.1*39";
    const VTG: &str = "$GPVTG,054.7,T,034.4,M,005.5,N,010.2,K*48";

    #[test]
    fn parses_gga() {
        match parse(GGA).unwrap() {
            Sentence::Gga(g) => {
                assert_eq!(g.time_s, Some(12.0 * 3600.0 + 35.0 * 60.0 + 19.0));
                assert!((g.lat.unwrap() - 48.117_3).abs() < 1e-5);
                assert!((g.lon.unwrap() - 11.516_666_7).abs() < 1e-5);
                assert_eq!(g.fix_quality, 1);
                assert_eq!(g.satellites, 8);
                assert_eq!(g.hdop, Some(0.9));
                assert_eq!(g.altitude_m, Some(545.4));
                assert_eq!(g.geoid_sep_m, Some(46.9));
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn parses_rmc_with_units_and_date() {
        match parse(RMC).unwrap() {
            Sentence::Rmc(r) => {
                assert!(r.valid);
                assert!((r.speed_ms.unwrap() - 22.4 * KNOTS_TO_MS).abs() < 1e-9);
                assert_eq!(r.course_deg, Some(84.4));
                assert_eq!(r.date, Some((1994, 3, 23)));
                assert!(r.lon.unwrap() > 0.0);
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn parses_gsa_dops() {
        match parse(GSA).unwrap() {
            Sentence::Gsa(g) => {
                assert_eq!(g.fix_type, 3);
                assert_eq!(g.pdop, Some(2.5));
                assert_eq!(g.hdop, Some(1.3));
                assert_eq!(g.vdop, Some(2.1));
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn parses_vtg() {
        match parse(VTG).unwrap() {
            Sentence::Vtg(v) => {
                assert_eq!(v.course_true_deg, Some(54.7));
                assert!((v.speed_ms.unwrap() - 5.5 * KNOTS_TO_MS).abs() < 1e-9);
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn southern_and_western_hemispheres_are_negative() {
        let line = "$GPGGA,000000,3652.910,S,17445.800,W,1,05,1.0,10.0,M,0.0,M,,";
        let sum = checksum(&line[1..]);
        let full = std::format!("{line}*{sum:02X}");
        match parse(&full).unwrap() {
            Sentence::Gga(g) => {
                assert!(g.lat.unwrap() < 0.0);
                assert!(g.lon.unwrap() < 0.0);
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn rejects_bad_checksum() {
        let bad = GGA.replace("*47", "*48");
        assert_eq!(parse(&bad), Err(NmeaError::BadChecksum));
    }

    #[test]
    fn rejects_missing_dollar_and_checksum() {
        assert_eq!(parse("GPGGA,1*00"), Err(NmeaError::MissingStart));
        assert_eq!(parse("$GPGGA,1,2"), Err(NmeaError::MissingChecksum));
    }

    #[test]
    fn rejects_out_of_range_latitude() {
        let body = "GPGGA,000000,9500.000,N,01131.000,E,1,08,0.9,10.0,M,0.0,M,,";
        let full = std::format!("${body}*{:02X}", checksum(body));
        assert_eq!(parse(&full), Err(NmeaError::BadField("lat")));
    }

    #[test]
    fn unknown_sentence_is_reported() {
        let body = "GPZDA,123519,23,03,1994,00,00";
        let full = std::format!("${body}*{:02X}", checksum(body));
        assert_eq!(parse(&full), Ok(Sentence::Other("ZDA")));
    }

    #[test]
    fn multibyte_address_does_not_panic() {
        // Found by the randomised parser test. A cut inside a 2-byte character must be an error.
        let body = "\u{e9}\u{e9}";
        let full = std::format!("${body}*{:02X}", checksum(body));
        assert!(matches!(parse(&full), Err(NmeaError::BadField("address"))));
    }

    #[test]
    fn tolerates_crlf() {
        let line = std::format!("{GGA}\r\n");
        assert!(parse(&line).is_ok());
    }
}
