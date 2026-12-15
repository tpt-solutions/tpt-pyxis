// Copyright (c) 2026 TPT Solutions
// SPDX-License-Identifier: MIT OR Apache-2.0
package tpt.pyxis.service;

import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.Service;
import android.content.Intent;
import android.content.pm.ServiceInfo;
import android.os.Build;
import android.os.IBinder;
import android.util.Log;

import java.io.File;
import java.io.IOException;

import tpt.pyxis.Pyxis;
import tpt.pyxis.Validator;
import tpt.pyxis.log.OfflineLog;
import tpt.pyxis.sensor.MockGnssSource;
import tpt.pyxis.sensor.MockImuSource;
import tpt.pyxis.sign.DeviceSigner;
import tpt.pyxis.sign.Enrolment;
import tpt.pyxis.sign.KeystoreSigner;
import tpt.pyxis.sign.TelemetryPayload;

/**
 * Foreground service that runs the telemetry pipeline in the background.
 *
 * <p>Once per second it takes a fix from {@link MockGnssSource}, adds the acceleration from
 * {@link MockImuSource}, checks it with {@link Validator} (which calls the native QF_LRA
 * checks), and for each accepted fix builds a signed UTP document with the Keystore device key
 * and appends it to the offline log. A persistent notification shows
 * the running totals. Logs go to the tag {@code PyxisService}.
 *
 * <p>The manifest must declare this service with {@code android:foregroundServiceType="location"}
 * (required from Android 14), and the app needs a location permission granted at run time.
 * The mock source does not read location yet; the real GNSS source will.
 */
public final class PyxisService extends Service {

    static final String TAG = "PyxisService";
    static final String CHANNEL_ID = "pyxis_telemetry";
    static final int NOTIFICATION_ID = 1;
    static final long PERIOD_MS = 1000L;
    /** Offline buffer directory, under the app's private files directory. */
    static final String BUFFER_DIR = "telemetry";
    static final String ENROLMENT_DIR = "enrolment";

    /** Inject a bad fix every 10th sample, so the rejection path runs during a short test. */
    private static final int SPOOF_EVERY = 10;

    /** Log a summary, and refresh the notification, every this many samples. */
    private static final int SUMMARY_EVERY = 5;

    /** The mock track moves due east. Real headings will come from the GNSS source. */
    private static final double MOCK_HEADING_DEG = 90.0;

    private final Validator validator = new Validator();
    private MockGnssSource source;
    private MockImuSource imu;
    private Thread worker;
    private volatile boolean running;

    @Override
    public void onCreate() {
        super.onCreate();
        createChannel();
    }

    @Override
    public int onStartCommand(Intent intent, int flags, int startId) {
        if (worker != null) {
            return START_STICKY;
        }
        Notification first = buildNotification("starting");
        if (Build.VERSION.SDK_INT >= 29) {
            startForeground(NOTIFICATION_ID, first, ServiceInfo.FOREGROUND_SERVICE_TYPE_LOCATION);
        } else {
            startForeground(NOTIFICATION_ID, first);
        }
        long origin = System.currentTimeMillis();
        source = new MockGnssSource(SPOOF_EVERY, origin);
        imu = new MockImuSource(origin);
        running = true;
        worker = new Thread(this::loop, "pyxis-telemetry");
        worker.start();
        return START_STICKY;
    }

    private void loop() {
        Signing signing = openSigning();
        OfflineLog buffer = openBuffer();
        long samples = 0;
        try {
            while (running) {
                Pyxis.Sample gnss = source.next();
                Pyxis.Sample fix = imu.next().applyTo(gnss);
                int reason = validator.accept(fix);
                samples++;

                if (reason != Pyxis.ACCEPTED) {
                    Log.w(TAG, "sample " + samples + " rejected, reason " + reason);
                } else if (buffer != null && signing != null) {
                    bufferSigned(buffer, signing, fix);
                }
                if (samples % SUMMARY_EVERY == 0) {
                    String text = "accepted " + validator.accepted()
                            + ", rejected " + validator.rejected()
                            + ", buffered " + (buffer == null ? 0 : buffer.nextOffset());
                    Log.i(TAG, "sample " + samples + ": " + text);
                    notifyStatus(text);
                }
                try {
                    Thread.sleep(PERIOD_MS);
                } catch (InterruptedException e) {
                    Thread.currentThread().interrupt();
                    break;
                }
            }
        } finally {
            closeBuffer(buffer);
        }
        Log.i(TAG, "stopped after " + samples + " samples");
    }

    /** The device key and the device id derived from it. */
    private static final class Signing {
        final DeviceSigner signer;
        final String deviceId;

        Signing(DeviceSigner signer, String deviceId) {
            this.signer = signer;
            this.deviceId = deviceId;
        }
    }

    /** Loads the Keystore device key. Null, with an error logged, if that is not possible. */
    private Signing openSigning() {
        try {
            KeystoreSigner signer = KeystoreSigner.loadOrCreate(getFilesDir());
            String id = TelemetryPayload.deviceIdFor(signer);
            Log.i(TAG, "device id " + id);
            writeEnrolmentRequest(signer);
            return new Signing(signer, id);
        } catch (Exception e) {
            Log.e(TAG, "device key unavailable; fixes will not be signed or stored", e);
            return null;
        }
    }

    /** Writes the enrolment request for an operator. A failure is logged and does not stop signing. */
    private void writeEnrolmentRequest(DeviceSigner signer) {
        try {
            File file = Enrolment.writeRequest(new File(getFilesDir(), ENROLMENT_DIR), signer);
            Log.i(TAG, "enrolment request written to " + file.getPath());
        } catch (Exception e) {
            Log.w(TAG, "enrolment request not written", e);
        }
    }

    /** Opens the offline buffer in the app's private files directory. Null if that fails. */
    private OfflineLog openBuffer() {
        try {
            return new OfflineLog(new File(getFilesDir(), BUFFER_DIR), OfflineLog.DEFAULT_SEGMENT_MAX_BYTES);
        } catch (IOException e) {
            Log.e(TAG, "offline buffer unavailable; fixes will not be stored", e);
            return null;
        }
    }

    private static void bufferSigned(OfflineLog buffer, Signing signing, Pyxis.Sample fix) {
        try {
            byte[] payload = TelemetryPayload.build(
                    signing.signer, signing.deviceId, fix, MOCK_HEADING_DEG, true, 0.0);
            buffer.append(payload);
        } catch (Exception e) {
            Log.e(TAG, "failed to sign or buffer a fix", e);
        }
    }

    private static void closeBuffer(OfflineLog buffer) {
        if (buffer == null) {
            return;
        }
        try {
            buffer.close();
        } catch (IOException e) {
            Log.e(TAG, "failed to close the offline buffer", e);
        }
    }

    @Override
    public void onDestroy() {
        running = false;
        if (worker != null) {
            worker.interrupt();
        }
        super.onDestroy();
    }

    @Override
    public IBinder onBind(Intent intent) {
        return null;
    }

    private void createChannel() {
        if (Build.VERSION.SDK_INT < 26) {
            return;
        }
        NotificationChannel channel = new NotificationChannel(
                CHANNEL_ID, "Telemetry", NotificationManager.IMPORTANCE_LOW);
        getSystemService(NotificationManager.class).createNotificationChannel(channel);
    }

    private void notifyStatus(String text) {
        NotificationManager nm = getSystemService(NotificationManager.class);
        if (nm != null) {
            nm.notify(NOTIFICATION_ID, buildNotification(text));
        }
    }

    @SuppressWarnings("deprecation") // Builder(Context) is the pre-API-26 path, used only below 26.
    private Notification buildNotification(String text) {
        Notification.Builder builder = Build.VERSION.SDK_INT >= 26
                ? new Notification.Builder(this, CHANNEL_ID)
                : new Notification.Builder(this);
        return builder
                .setContentTitle("Pyxis telemetry")
                .setContentText(text)
                .setSmallIcon(android.R.drawable.ic_menu_mylocation)
                .setOngoing(true)
                .build();
    }
}
