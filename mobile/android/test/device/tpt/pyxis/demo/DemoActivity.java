// Copyright (c) 2026 TPT Solutions
// SPDX-License-Identifier: MIT OR Apache-2.0
package tpt.pyxis.demo;

import android.Manifest;
import android.app.Activity;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.os.Build;
import android.os.Bundle;
import android.util.Log;

import tpt.pyxis.service.BatteryExemption;
import tpt.pyxis.service.PyxisService;

/**
 * Launcher for the demo. Asks for the permissions the service needs, asks for the battery
 * exemption, and starts {@link PyxisService}. The service keeps running after this Activity
 * is closed.
 */
public final class DemoActivity extends Activity {

    private static final String TAG = "PyxisDemo";
    private static final int REQUEST_PERMISSIONS = 1;

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);
        if (Build.VERSION.SDK_INT >= 23) {
            requestPermissions(new String[] {
                    Manifest.permission.ACCESS_FINE_LOCATION,
                    Manifest.permission.POST_NOTIFICATIONS,
            }, REQUEST_PERMISSIONS);
        } else {
            startTelemetry();
        }
    }

    @Override
    public void onRequestPermissionsResult(int requestCode, String[] permissions, int[] grantResults) {
        super.onRequestPermissionsResult(requestCode, permissions, grantResults);
        if (requestCode == REQUEST_PERMISSIONS) {
            startTelemetry();
        }
    }

    private void startTelemetry() {
        // A location-type foreground service needs a location permission at start (API 34+).
        if (checkSelfPermission(Manifest.permission.ACCESS_FINE_LOCATION)
                != PackageManager.PERMISSION_GRANTED) {
            Log.w(TAG, "location permission not granted; service not started");
            return;
        }
        startForegroundService(new Intent(this, PyxisService.class));

        Log.i(TAG, "battery exempt: " + BatteryExemption.isExempt(this));
        Intent exemption = BatteryExemption.requestIntent(this);
        if (exemption != null) {
            startActivity(exemption);
        }
    }
}
