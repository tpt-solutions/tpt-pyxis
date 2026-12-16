// Copyright (c) 2026 TPT Solutions
// SPDX-License-Identifier: MIT OR Apache-2.0
// UNVERIFIED: not compiled yet. Port of mobile/android/java/tpt/pyxis/sensor/MockTrack.java.

/// The motion profile shared by the mock GNSS and IMU sources. One step is one second. Every 30
/// steps: accelerate at 1.5 m/s^2 for 10 steps, cruise for 10, brake at 1.5 m/s^2 for 10. Speed
/// starts at 10 m/s and stays between 10 and 25 m/s.
public enum MockTrack {
    public static let stepMs: Int64 = 1000
    static let startSpeedMs = 10.0
    static let accelMs2 = 1.5
    static let phaseSteps = 10
    static let cycleSteps = 3 * phaseSteps

    /// Longitudinal acceleration over the step that ends at `step` (1 or more), m/s^2.
    public static func accelAt(_ step: Int) -> Double {
        precondition(step >= 1, "step must be at least 1")
        let phase = (step - 1) % cycleSteps
        if phase < phaseSteps { return accelMs2 }
        if phase < 2 * phaseSteps { return 0 }
        return -accelMs2
    }

    /// Speed at `step` (0 or more), m/s. Speed is periodic: each full cycle adds up to zero.
    public static func speedAt(_ step: Int) -> Double {
        precondition(step >= 0, "step must not be negative")
        var speed = startSpeedMs
        for k in stride(from: 1, through: step % cycleSteps, by: 1) {
            speed += accelAt(k)
        }
        return speed
    }
}
