// Copyright (c) 2026 TPT Solutions
// SPDX-License-Identifier: MIT OR Apache-2.0
// UNVERIFIED: not compiled yet. Port of mobile/android/java/tpt/pyxis/sensor/MockGnssSource.java.
import Foundation

/// Simulated GNSS source. Starts at Auckland and follows `MockTrack`. Every `spoofEvery`-th fix is
/// shifted 0.5 degrees east, which the implied-speed check must reject. GNSS carries no
/// acceleration, so the fix's acceleration is 0; pair it with a `MockImuSource` reading.
public final class MockGnssSource {
    static let startLat = -36.8485
    static let startLon = 174.7633
    static let altitudeM = 20.0
    static let metresPerDegLat = 111_320.0
    static let spoofShiftDeg = 0.5

    private let spoofEvery: Int
    private let startTimeMs: Int64
    private var count = 0
    private var lat = startLat
    private var lon = startLon

    /// - Parameters:
    ///   - spoofEvery: inject a jump into every n-th fix; 0 disables injection
    ///   - startTimeMs: UTC milliseconds of the time origin
    public init(spoofEvery: Int, startTimeMs: Int64) {
        precondition(spoofEvery >= 0, "spoofEvery must not be negative")
        self.spoofEvery = spoofEvery
        self.startTimeMs = startTimeMs
    }

    public func next() -> Sample {
        count += 1
        let speedBefore = MockTrack.speedAt(count - 1)
        let speed = MockTrack.speedAt(count)
        // Distance over the step is the mean of the speeds at its two ends.
        let metresEast = (speedBefore + speed) / 2 * (Double(MockTrack.stepMs) / 1000)
        lon += metresEast / (MockGnssSource.metresPerDegLat * cos(lat * .pi / 180))

        var outLon = lon
        if spoofEvery > 0 && count % spoofEvery == 0 {
            outLon += MockGnssSource.spoofShiftDeg
        }
        return Sample(timestampMs: startTimeMs + Int64(count) * MockTrack.stepMs, lat: lat,
                      lon: outLon, altM: MockGnssSource.altitudeM, speedMs: speed, accelMs2: 0)
    }
}
