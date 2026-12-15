// Copyright (c) 2026 TPT Solutions
// SPDX-License-Identifier: MIT OR Apache-2.0
//! Geodesic distance: Haversine (spherical) and Vincenty (WGS-84 ellipsoid).

use libm::{atan, atan2, cos, sin, sqrt, tan};

/// Mean Earth radius used by Haversine, in metres (IUGG mean radius).
pub const EARTH_RADIUS_M: f64 = 6_371_008.8;
/// WGS-84 semi-major axis, metres.
pub const WGS84_A: f64 = 6_378_137.0;
/// WGS-84 flattening.
pub const WGS84_F: f64 = 1.0 / 298.257_223_563;

/// Maximum Vincenty iterations before giving up (antipodal points).
const VINCENTY_MAX_ITER: usize = 200;
const VINCENTY_TOL: f64 = 1e-12;

/// Error from [`vincenty_inverse`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GeoError {
    /// The iteration did not converge, typically for nearly antipodal points.
    NoConvergence,
}

fn rad(deg: f64) -> f64 {
    deg * core::f64::consts::PI / 180.0
}

/// Great-circle distance in metres on a sphere of radius [`EARTH_RADIUS_M`].
/// Inputs are decimal degrees.
pub fn haversine_m(lat1: f64, lon1: f64, lat2: f64, lon2: f64) -> f64 {
    let phi1 = rad(lat1);
    let phi2 = rad(lat2);
    let dphi = rad(lat2 - lat1);
    let dlambda = rad(lon2 - lon1);
    let a = sin(dphi / 2.0) * sin(dphi / 2.0)
        + cos(phi1) * cos(phi2) * sin(dlambda / 2.0) * sin(dlambda / 2.0);
    let a = a.clamp(0.0, 1.0);
    let c = 2.0 * atan2(sqrt(a), sqrt(1.0 - a));
    EARTH_RADIUS_M * c
}

/// Initial bearing from point 1 to point 2, degrees clockwise from north, in [0, 360).
pub fn initial_bearing_deg(lat1: f64, lon1: f64, lat2: f64, lon2: f64) -> f64 {
    let phi1 = rad(lat1);
    let phi2 = rad(lat2);
    let dlambda = rad(lon2 - lon1);
    let y = sin(dlambda) * cos(phi2);
    let x = cos(phi1) * sin(phi2) - sin(phi1) * cos(phi2) * cos(dlambda);
    let theta = atan2(y, x) * 180.0 / core::f64::consts::PI;
    (theta + 360.0) % 360.0
}

/// Geodesic distance on the WGS-84 ellipsoid in metres (Vincenty's inverse formula).
pub fn vincenty_inverse(lat1: f64, lon1: f64, lat2: f64, lon2: f64) -> Result<f64, GeoError> {
    if lat1 == lat2 && lon1 == lon2 {
        return Ok(0.0);
    }
    let a = WGS84_A;
    let f = WGS84_F;
    let b = (1.0 - f) * a;

    let big_l = rad(lon2 - lon1);
    let u1 = atan((1.0 - f) * tan(rad(lat1)));
    let u2 = atan((1.0 - f) * tan(rad(lat2)));
    let (sin_u1, cos_u1) = (sin(u1), cos(u1));
    let (sin_u2, cos_u2) = (sin(u2), cos(u2));

    let mut lambda = big_l;
    let mut sin_sigma;
    let mut cos_sigma;
    let mut sigma;
    let mut cos_sq_alpha;
    let mut cos_2sm;
    let mut iter = 0;
    loop {
        let (sin_lambda, cos_lambda) = (sin(lambda), cos(lambda));
        let t1 = cos_u2 * sin_lambda;
        let t2 = cos_u1 * sin_u2 - sin_u1 * cos_u2 * cos_lambda;
        sin_sigma = sqrt(t1 * t1 + t2 * t2);
        if sin_sigma == 0.0 {
            return Ok(0.0);
        }
        cos_sigma = sin_u1 * sin_u2 + cos_u1 * cos_u2 * cos_lambda;
        sigma = atan2(sin_sigma, cos_sigma);
        let sin_alpha = cos_u1 * cos_u2 * sin_lambda / sin_sigma;
        cos_sq_alpha = 1.0 - sin_alpha * sin_alpha;
        cos_2sm = if cos_sq_alpha != 0.0 {
            cos_sigma - 2.0 * sin_u1 * sin_u2 / cos_sq_alpha
        } else {
            0.0
        };
        let c = f / 16.0 * cos_sq_alpha * (4.0 + f * (4.0 - 3.0 * cos_sq_alpha));
        let prev = lambda;
        lambda = big_l
            + (1.0 - c)
                * f
                * sin_alpha
                * (sigma
                    + c * sin_sigma * (cos_2sm + c * cos_sigma * (-1.0 + 2.0 * cos_2sm * cos_2sm)));
        if (lambda - prev).abs() < VINCENTY_TOL {
            break;
        }
        iter += 1;
        if iter >= VINCENTY_MAX_ITER {
            return Err(GeoError::NoConvergence);
        }
    }

    let u_sq = cos_sq_alpha * (a * a - b * b) / (b * b);
    let big_a = 1.0 + u_sq / 16384.0 * (4096.0 + u_sq * (-768.0 + u_sq * (320.0 - 175.0 * u_sq)));
    let big_b = u_sq / 1024.0 * (256.0 + u_sq * (-128.0 + u_sq * (74.0 - 47.0 * u_sq)));
    let d_sigma = big_b
        * sin_sigma
        * (cos_2sm
            + big_b / 4.0
                * (cos_sigma * (-1.0 + 2.0 * cos_2sm * cos_2sm)
                    - big_b / 6.0
                        * cos_2sm
                        * (-3.0 + 4.0 * sin_sigma * sin_sigma)
                        * (-3.0 + 4.0 * cos_2sm * cos_2sm)));
    Ok(b * big_a * (sigma - d_sigma))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_degree_of_latitude_on_the_equator() {
        let d = haversine_m(0.0, 0.0, 1.0, 0.0);
        // 2 * pi * R / 360 with R = 6371008.8 m
        assert!((d - 111_195.080).abs() < 0.01, "{d}");
    }

    #[test]
    fn haversine_is_symmetric_and_zero_at_identity() {
        assert_eq!(haversine_m(-36.85, 174.76, -36.85, 174.76), 0.0);
        let a = haversine_m(-36.85, 174.76, -41.29, 174.78);
        let b = haversine_m(-41.29, 174.78, -36.85, 174.76);
        assert!((a - b).abs() < 1e-6);
    }

    #[test]
    fn vincenty_matches_published_geodesic() {
        // Geoscience Australia worked example: Flinders Peak to Buninyong.
        // Coordinates are the published DMS values converted to decimal degrees:
        // 37 57 03.72030 S, 144 25 29.52440 E and 37 39 10.15610 S, 143 55 35.38390 E.
        let d = vincenty_inverse(
            -37.951_033_416_667,
            144.424_867_888_889,
            -37.652_821_138_889,
            143.926_495_527_778,
        )
        .unwrap();
        assert!((d - 54_972.271).abs() < 0.01, "{d}");
    }

    #[test]
    fn vincenty_agrees_with_haversine_within_half_percent() {
        let v = vincenty_inverse(-36.8485, 174.7633, -41.2865, 174.7762).unwrap();
        let h = haversine_m(-36.8485, 174.7633, -41.2865, 174.7762);
        assert!(((v - h) / v).abs() < 0.005, "v={v} h={h}");
    }

    #[test]
    fn bearing_due_east_and_north() {
        assert!((initial_bearing_deg(0.0, 0.0, 0.0, 1.0) - 90.0).abs() < 1e-9);
        assert!(initial_bearing_deg(0.0, 0.0, 1.0, 0.0).abs() < 1e-9);
    }
}
