// Copyright (c) 2026 TPT Solutions
// SPDX-License-Identifier: MIT OR Apache-2.0
package tpt.pyxis.check;

import android.app.Activity;
import android.os.Bundle;
import android.util.Log;

import tpt.pyxis.PyxisHostCheck;
import tpt.pyxis.sign.KeystoreSigner;

/**
 * On-device check. Starting this Activity runs the bridge checks once, logs each result under
 * the tag PyxisCheck, and finishes. The result is read from logcat (see mobile/android/README.md).
 */
public final class CheckActivity extends Activity {

    static final String TAG = "PyxisCheck";

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);
        int failed;
        try {
            failed = PyxisHostCheck.run(getCacheDir(), KeystoreSigner.loadOrCreate(getFilesDir()));
        } catch (Exception e) {
            Log.e(TAG, "device key unavailable", e);
            failed = 1;
        }
        Log.i(TAG, failed == 0 ? "RESULT: ALL PASSED" : "RESULT: FAILED " + failed);
        finish();
    }
}
