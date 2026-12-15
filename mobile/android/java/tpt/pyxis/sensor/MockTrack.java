// Copyright (c) 2026 TPT Solutions
// SPDX-License-Identifier: MIT OR Apache-2.0
package tpt.pyxis.sensor;

/**
 * The motion profile shared by the mock GNSS and IMU sources. No Android dependency.
 *
 * One step is one second. Every 30 steps the vehicle accelerates at 1.5 m/s^2 for 10 steps,
 * cruises for 10 steps, then brakes at 1.5 m/s^2 for 10 steps. It starts at 10 m/s, so speed
 * stays between 10 and 25 m/s and returns to 10 m/s at the end of each cycle.
 *
 * Both sources read this profile, so the speed in GNSS fixes and the acceleration from the IMU
 * always agree.
 */
public final class MockTrack {

    /** Time between fixes and IMU readings, milliseconds. */
    public static final long STEP_MS = 1000L;

    static final double START_SPEED_MS = 10.0;
    static final double ACCEL_MS2 = 1.5;
    static final int PHASE_STEPS = 10;
    static final int CYCLE_STEPS = 3 * PHASE_STEPS;

    private MockTrack() {
    }

    /**
     * Longitudinal acceleration over the step that ends at {@code step}, in m/s^2.
     *
     * @param step 1 or more
     */
    public static double accelAt(long step) {
        if (step < 1) {
            throw new IllegalArgumentException("step must be at least 1");
        }
        int phase = (int) ((step - 1) % CYCLE_STEPS);
        if (phase < PHASE_STEPS) {
            return ACCEL_MS2;
        }
        if (phase < 2 * PHASE_STEPS) {
            return 0.0;
        }
        return -ACCEL_MS2;
    }

    /**
     * Speed at {@code step}, in m/s. Each step adds the acceleration of that step, so the speed
     * at step n is the speed at step n-1 plus {@code accelAt(n)} for a one-second step.
     *
     * @param step 0 or more; step 0 is the start
     */
    public static double speedAt(long step) {
        if (step < 0) {
            throw new IllegalArgumentException("step must not be negative");
        }
        int inCycle = (int) (step % CYCLE_STEPS);
        double speed = START_SPEED_MS;
        for (int k = 1; k <= inCycle; k++) {
            speed += accelAt(k) * (STEP_MS / 1000.0);
        }
        return speed;
    }
}
