// Copyright (c) 2026 TPT Solutions
// SPDX-License-Identifier: MIT OR Apache-2.0
package tpt.pyxis.service;

import android.content.Context;
import android.content.Intent;
import android.net.Uri;
import android.os.PowerManager;

/**
 * Helper for the battery-optimisation exemption. Doze and app standby can stop background
 * telemetry, so the app asks the user to exempt it.
 *
 * The app must declare {@code android.permission.REQUEST_IGNORE_BATTERY_OPTIMIZATIONS}.
 * Google Play restricts that permission, so a store release may need a different flow.
 */
public final class BatteryExemption {

    private BatteryExemption() {
    }

    /** True if the system already exempts this app from battery optimisation. */
    public static boolean isExempt(Context context) {
        PowerManager pm = context.getSystemService(PowerManager.class);
        return pm != null && pm.isIgnoringBatteryOptimizations(context.getPackageName());
    }

    /**
     * An intent that opens the system dialog asking the user to exempt this app. Call
     * {@code startActivity} with it. Returns null if the app is already exempt.
     */
    public static Intent requestIntent(Context context) {
        if (isExempt(context)) {
            return null;
        }
        return new Intent(android.provider.Settings.ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS,
                Uri.parse("package:" + context.getPackageName()));
    }
}
