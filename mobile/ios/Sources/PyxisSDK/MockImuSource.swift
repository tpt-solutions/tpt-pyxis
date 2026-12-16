// Copyright (c) 2026 TPT Solutions
// SPDX-License-Identifier: MIT OR Apache-2.0
// UNVERIFIED: not compiled yet. Port of mobile/android/java/tpt/pyxis/sensor/MockImuSource.java.

/// Simulated IMU: the longitudinal acceleration of `MockTrack`, one noise-free reading per second,
/// on the same time base as `MockGnssSource`.
public final class MockImuSource {

    public struct Reading: Equatable {
        /// UTC milliseconds.
        public let timestampMs: Int64
        /// Longitudinal acceleration, m/s^2. Positive is forward.
        public let accelLongitudinalMs2: Double

        /// Returns `fix` with this reading's acceleration, or nil if the times differ.
        public func applying(to fix: Sample) -> Sample? {
            guard fix.timestampMs == timestampMs else { return nil }
            var out = fix
            out.accelMs2 = accelLongitudinalMs2
            return out
        }
    }

    private let startTimeMs: Int64
    private var count = 0

    public init(startTimeMs: Int64) {
        self.startTimeMs = startTimeMs
    }

    public func next() -> Reading {
        count += 1
        return Reading(timestampMs: startTimeMs + Int64(count) * MockTrack.stepMs,
                       accelLongitudinalMs2: MockTrack.accelAt(count))
    }
}
