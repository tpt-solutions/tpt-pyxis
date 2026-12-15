// Copyright (c) 2026 TPT Solutions
// SPDX-License-Identifier: MIT OR Apache-2.0
//! Kalman filters for speed and altitude (1D) and GNSS position fused with
//! IMU acceleration (2D).
//!
//! The 2D filter uses a constant-acceleration-input model in a local planar
//! frame (metres). State is `[px, vx, py, vy]`. Acceleration from the IMU is
//! a control input; process noise follows the white-noise-acceleration model
//! with spectral density `q`.

/// Scalar Kalman filter with a random-walk-plus-control model:
/// `x' = x + u * dt`, `p' = p + q * dt`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Kalman1D {
    /// State estimate.
    pub x: f64,
    /// Estimate variance.
    pub p: f64,
    /// Process noise spectral density (variance per second).
    pub q: f64,
}

impl Kalman1D {
    /// Create a filter with initial estimate `x0`, variance `p0`, and process noise `q`.
    pub fn new(x0: f64, p0: f64, q: f64) -> Self {
        Kalman1D { x: x0, p: p0, q }
    }

    /// Propagate by `dt` seconds with control input `u` (e.g. accelerometer reading).
    /// Negative `dt` is treated as zero.
    pub fn predict(&mut self, u: f64, dt: f64) {
        let dt = dt.max(0.0);
        self.x += u * dt;
        self.p += self.q * dt;
    }

    /// Fuse a measurement `z` with variance `r`. Returns the Kalman gain.
    pub fn update(&mut self, z: f64, r: f64) -> f64 {
        let k = self.p / (self.p + r);
        self.x += k * (z - self.x);
        self.p *= 1.0 - k;
        k
    }
}

type Mat4 = [[f64; 4]; 4];

fn mat_zero() -> Mat4 {
    [[0.0; 4]; 4]
}

fn mat_mul(a: &Mat4, b: &Mat4) -> Mat4 {
    let mut out = mat_zero();
    for i in 0..4 {
        for j in 0..4 {
            let mut s = 0.0;
            for k in 0..4 {
                s += a[i][k] * b[k][j];
            }
            out[i][j] = s;
        }
    }
    out
}

fn mat_transpose(a: &Mat4) -> Mat4 {
    let mut out = mat_zero();
    for i in 0..4 {
        for j in 0..4 {
            out[i][j] = a[j][i];
        }
    }
    out
}

/// 2D position/velocity filter fusing GNSS position with IMU acceleration.
#[derive(Debug, Clone, PartialEq)]
pub struct Kalman2D {
    /// State `[px, vx, py, vy]` in metres and metres per second.
    pub x: [f64; 4],
    /// State covariance.
    pub p: Mat4,
    /// Process noise spectral density (m²/s⁴ per axis).
    pub q: f64,
}

impl Kalman2D {
    /// Initialise at position `(px, py)` with zero velocity. `pos_var` and `vel_var`
    /// are the initial variances; `q` is the acceleration noise spectral density.
    pub fn new(px: f64, py: f64, pos_var: f64, vel_var: f64, q: f64) -> Self {
        let mut p = mat_zero();
        p[0][0] = pos_var;
        p[1][1] = vel_var;
        p[2][2] = pos_var;
        p[3][3] = vel_var;
        Kalman2D {
            x: [px, 0.0, py, 0.0],
            p,
            q,
        }
    }

    /// Current position estimate `(px, py)`.
    pub fn position(&self) -> (f64, f64) {
        (self.x[0], self.x[2])
    }

    /// Current velocity estimate `(vx, vy)`.
    pub fn velocity(&self) -> (f64, f64) {
        (self.x[1], self.x[3])
    }

    /// Propagate by `dt` seconds with IMU acceleration `(ax, ay)` in m/s².
    pub fn predict(&mut self, ax: f64, ay: f64, dt: f64) {
        let dt = dt.max(0.0);
        let h = 0.5 * dt * dt;
        // State transition F and control B applied directly.
        let x = self.x;
        self.x = [
            x[0] + dt * x[1] + h * ax,
            x[1] + dt * ax,
            x[2] + dt * x[3] + h * ay,
            x[3] + dt * ay,
        ];

        let mut f = mat_zero();
        f[0][0] = 1.0;
        f[0][1] = dt;
        f[1][1] = 1.0;
        f[2][2] = 1.0;
        f[2][3] = dt;
        f[3][3] = 1.0;

        // White-noise acceleration process noise, independent per axis.
        let q = self.q;
        let q11 = q * dt * dt * dt / 3.0;
        let q12 = q * dt * dt / 2.0;
        let q22 = q * dt;
        let mut qm = mat_zero();
        qm[0][0] = q11;
        qm[0][1] = q12;
        qm[1][0] = q12;
        qm[1][1] = q22;
        qm[2][2] = q11;
        qm[2][3] = q12;
        qm[3][2] = q12;
        qm[3][3] = q22;

        let fp = mat_mul(&f, &self.p);
        let mut p = mat_mul(&fp, &mat_transpose(&f));
        for i in 0..4 {
            for j in 0..4 {
                p[i][j] += qm[i][j];
            }
        }
        self.p = p;
    }

    /// Fuse a GNSS position fix `(zx, zy)` with isotropic measurement variance `r` (m²).
    pub fn update_position(&mut self, zx: f64, zy: f64, r: f64) {
        // H selects px (index 0) and py (index 2). S = H P H^T + R is 2x2.
        let s00 = self.p[0][0] + r;
        let s01 = self.p[0][2];
        let s10 = self.p[2][0];
        let s11 = self.p[2][2] + r;
        let det = s00 * s11 - s01 * s10;
        if det.abs() < f64::MIN_POSITIVE {
            return;
        }
        let i00 = s11 / det;
        let i01 = -s01 / det;
        let i10 = -s10 / det;
        let i11 = s00 / det;

        // K = P H^T S^-1, a 4x2 matrix. P H^T has columns P[:,0] and P[:,2].
        let mut k = [[0.0f64; 2]; 4];
        for i in 0..4 {
            let c0 = self.p[i][0];
            let c1 = self.p[i][2];
            k[i][0] = c0 * i00 + c1 * i10;
            k[i][1] = c0 * i01 + c1 * i11;
        }

        let innov0 = zx - self.x[0];
        let innov1 = zy - self.x[2];
        for i in 0..4 {
            self.x[i] += k[i][0] * innov0 + k[i][1] * innov1;
        }

        // P = (I - K H) P, where K H has columns 0 and 2 filled from K.
        let mut kh = mat_zero();
        for i in 0..4 {
            kh[i][0] = k[i][0];
            kh[i][2] = k[i][1];
        }
        let mut ikh = mat_zero();
        for i in 0..4 {
            for j in 0..4 {
                let identity = if i == j { 1.0 } else { 0.0 };
                ikh[i][j] = identity - kh[i][j];
            }
        }
        self.p = mat_mul(&ikh, &self.p);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kalman_1d_converges_to_constant() {
        let mut kf = Kalman1D::new(0.0, 100.0, 0.01);
        for _ in 0..200 {
            kf.predict(0.0, 0.1);
            kf.update(12.0, 0.5);
        }
        assert!((kf.x - 12.0).abs() < 0.05, "x={}", kf.x);
        assert!(kf.p < 0.5);
    }

    #[test]
    fn kalman_1d_follows_control_input() {
        // Pure integration of a constant 2 m/s² input with no measurements.
        let mut kf = Kalman1D::new(0.0, 0.0, 0.0);
        for _ in 0..10 {
            kf.predict(2.0, 0.5);
        }
        assert!((kf.x - 10.0).abs() < 1e-12);
    }

    #[test]
    fn kalman_2d_tracks_constant_velocity_from_noise_free_fixes() {
        // Truth: starts at (100, -50), moves at (3, -4) m/s.
        let mut kf = Kalman2D::new(0.0, 0.0, 1e4, 1e2, 0.05);
        let dt = 0.1;
        for step in 1..=400 {
            let t = step as f64 * dt;
            kf.predict(0.0, 0.0, dt);
            kf.update_position(100.0 + 3.0 * t, -50.0 - 4.0 * t, 0.01);
        }
        let (px, py) = kf.position();
        let (vx, vy) = kf.velocity();
        assert!((px - (100.0 + 3.0 * 40.0)).abs() < 0.05, "px={px}");
        assert!((py - (-50.0 - 4.0 * 40.0)).abs() < 0.05, "py={py}");
        assert!((vx - 3.0).abs() < 0.05, "vx={vx}");
        assert!((vy + 4.0).abs() < 0.05, "vy={vy}");
    }

    #[test]
    fn kalman_2d_imu_bridges_gnss_gap() {
        // Accelerate at 1 m/s² along x for 5 s with no GNSS, then check the prediction.
        let mut kf = Kalman2D::new(0.0, 0.0, 1.0, 1.0, 0.001);
        for _ in 0..50 {
            kf.predict(1.0, 0.0, 0.1);
        }
        let (px, _) = kf.position();
        assert!((px - 12.5).abs() < 1e-9, "px={px}");
        let (vx, _) = kf.velocity();
        assert!((vx - 5.0).abs() < 1e-9, "vx={vx}");
    }

    #[test]
    fn covariance_stays_symmetric_and_positive() {
        let mut kf = Kalman2D::new(0.0, 0.0, 25.0, 4.0, 0.5);
        for i in 0..100 {
            kf.predict(0.3, -0.2, 0.05);
            if i % 3 == 0 {
                kf.update_position(0.1 * i as f64, 0.0, 4.0);
            }
        }
        for i in 0..4 {
            assert!(kf.p[i][i] > 0.0, "diag {i} = {}", kf.p[i][i]);
            for j in 0..4 {
                assert!((kf.p[i][j] - kf.p[j][i]).abs() < 1e-6, "asym at {i},{j}");
            }
        }
    }
}
