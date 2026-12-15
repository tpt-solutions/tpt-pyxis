// Copyright (c) 2026 TPT Solutions
// SPDX-License-Identifier: MIT OR Apache-2.0
package tpt.pyxis.sensor;

import tpt.pyxis.Pyxis;

/**
 * Simulated GNSS source for development and tests. No Android dependency.
 *
 * The true track moves east at a constant 10 m/s, one fix per second, at Auckland. Every
 * {@code spoofEvery}-th output is shifted 0.5 degrees east, which the QF_LRA implied-speed
 * check must reject. The true track is not affected by the shift.
 *
 * IMU data is not simulated yet. Acceleration is always reported as 0.
 */
public final class MockGnssSource {

    private static final double START_LAT = -36.8485;
    private static final double START_LON = 174.7633;
    private static final double ALTITUDE_M = 20.0;
    private static final double SPEED_MS = 10.0;
    private static final long STEP_MS = 1000L;
    private static final double METRES_PER_DEG_LAT = 111_320.0;
    private static final double SPOOF_SHIFT_DEG = 0.5;

    private final int spoofEvery;
    private final long startTimeMs;
    private long count;
    private double lat = START_LAT;
    private double lon = START_LON;

    /**
     * @param spoofEvery inject a jump into every n-th output; 0 disables injection
     * @param startTimeMs UTC milliseconds of the time origin; fixes are timed from here
     */
    public MockGnssSource(int spoofEvery, long startTimeMs) {
        if (spoofEvery < 0) {
            throw new IllegalArgumentException("spoofEvery must not be negative");
        }
        this.spoofEvery = spoofEvery;
        this.startTimeMs = startTimeMs;
    }

    /** Returns the next fix. */
    public Pyxis.Sample next() {
        count++;
        double metresEast = SPEED_MS * (STEP_MS / 1000.0);
        lon += metresEast / (METRES_PER_DEG_LAT * Math.cos(Math.toRadians(lat)));

        double outLon = lon;
        if (spoofEvery > 0 && count % spoofEvery == 0) {
            outLon += SPOOF_SHIFT_DEG;
        }
        return new Pyxis.Sample(startTimeMs + count * STEP_MS, lat, outLon, ALTITUDE_M, SPEED_MS, 0.0);
    }
}
