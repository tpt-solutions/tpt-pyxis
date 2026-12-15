// Copyright (c) 2026 TPT Solutions
// SPDX-License-Identifier: MIT OR Apache-2.0
package tpt.pyxis.sensor;

import tpt.pyxis.Pyxis;

/**
 * Simulated IMU for development and tests. No Android dependency.
 *
 * It reports the longitudinal acceleration of {@link MockTrack}, one reading per second, noise
 * free, on the same time base as {@link MockGnssSource}. Real IMUs report much faster and with
 * bias and noise; this mock does not model those yet.
 */
public final class MockImuSource {

    /** One IMU reading: its time and the longitudinal acceleration in m/s^2. */
    public static final class Reading {
        /** UTC milliseconds. */
        public final long timestampMs;
        /** Longitudinal acceleration, m/s^2. Positive is forward. */
        public final double accelLongitudinalMs2;

        public Reading(long timestampMs, double accelLongitudinalMs2) {
            this.timestampMs = timestampMs;
            this.accelLongitudinalMs2 = accelLongitudinalMs2;
        }

        /**
         * Returns {@code fix} with this reading's acceleration in place of the fix's own value.
         *
         * @throws IllegalArgumentException if the timestamps differ, since the reading and the
         *         fix must describe the same step
         */
        public Pyxis.Sample applyTo(Pyxis.Sample fix) {
            if (fix.timestampMs != timestampMs) {
                throw new IllegalArgumentException("fix and IMU reading are not for the same time");
            }
            return new Pyxis.Sample(fix.timestampMs, fix.lat, fix.lon, fix.altM, fix.speedMs,
                    accelLongitudinalMs2);
        }
    }

    private final long startTimeMs;
    private long count;

    /** @param startTimeMs UTC milliseconds of the time origin; must match the GNSS source */
    public MockImuSource(long startTimeMs) {
        this.startTimeMs = startTimeMs;
    }

    /** Returns the next reading, one step after the previous one. */
    public Reading next() {
        count++;
        return new Reading(startTimeMs + count * MockTrack.STEP_MS, MockTrack.accelAt(count));
    }
}
