// Copyright (c) 2026 TPT Solutions
// SPDX-License-Identifier: MIT OR Apache-2.0
package tpt.pyxis;

/**
 * Checks a stream of samples against the QF_LRA transition rules, one sample at a time.
 *
 * A rejected sample is not used as the baseline for the next check, so one bad fix cannot
 * make the following good fixes look wrong. Not thread-safe: use from one thread.
 */
public final class Validator {

    /** Reason codes are 0..10 today. Anything else is counted as "other". */
    private static final int REASON_SLOTS = 16;

    private Pyxis.Sample last;
    private int accepted;
    private int rejected;
    private final int[] byReason = new int[REASON_SLOTS];

    /**
     * Checks {@code next} against the last accepted sample.
     *
     * @return the reason code, {@link Pyxis#ACCEPTED} if the sample was accepted
     */
    public int accept(Pyxis.Sample next) {
        int reason = Pyxis.checkTransition(last, next);
        if (reason == Pyxis.ACCEPTED) {
            last = next;
            accepted++;
        } else {
            rejected++;
            if (reason >= 0 && reason < REASON_SLOTS) {
                byReason[reason]++;
            }
        }
        return reason;
    }

    public int accepted() {
        return accepted;
    }

    public int rejected() {
        return rejected;
    }

    /** How many samples were rejected with this reason code. */
    public int reasonCount(int reason) {
        return (reason >= 0 && reason < REASON_SLOTS) ? byReason[reason] : 0;
    }
}
