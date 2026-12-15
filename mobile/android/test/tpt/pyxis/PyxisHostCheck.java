// Copyright (c) 2026 TPT Solutions
// SPDX-License-Identifier: MIT OR Apache-2.0
package tpt.pyxis;

import java.io.File;
import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import tpt.pyxis.log.OfflineLogCheck;
import tpt.pyxis.sign.DeviceSigner;
import tpt.pyxis.sign.SoftwareSigner;
import tpt.pyxis.sign.UtpCheck;
import tpt.pyxis.sensor.MockGnssSource;
import tpt.pyxis.sign.Enrolment;
import tpt.pyxis.sign.TelemetryPayload;
import tpt.pyxis.sensor.MockImuSource;
import tpt.pyxis.sensor.MockTrack;

/**
 * Host-JVM check of the JNI bridge. Runs the same Pyxis wrapper the Android app uses, against
 * a library built for the host (see mobile/android/README.md). Exits non-zero on any failure.
 *
 * Reason codes are those of pyxis-core qf_lra::Reason: 2 LatRange, 5 Speed, 7 TimeNotIncreasing,
 * 9 ImpliedSpeed.
 */
public final class PyxisHostCheck {

    private static int failures = 0;

    public static void main(String[] args) throws Exception {
        File scratch = java.nio.file.Files.createTempDirectory("pyxis-check").toFile();
        int failed = run(scratch, new SoftwareSigner());
        if (failed > 0) {
            System.out.println("FAILED: " + failed);
            System.exit(1);
        }
        System.out.println("ALL PASSED");
    }

    /**
     * Runs every check, prints one line per check, and returns the number that failed.
     *
     * @param scratchDir a writable directory for the log checks (the app cache dir on device)
     * @param signer the device key used for the signed-payload checks
     */
    public static int run(File scratchDir, DeviceSigner signer) throws Exception {
        failures = 0;

        // Loading Pyxis runs its static initialiser, which checks the ABI version.
        check("abi version matches wrapper", Pyxis.abiVersion() == Pyxis.EXPECTED_ABI_VERSION);

        // Auckland to Wellington, about 493 km.
        double h = Pyxis.haversineM(-36.8485, 174.7633, -41.2865, 174.7762);
        check("haversine Auckland-Wellington in 490..496 km", h > 490_000 && h < 496_000);

        double v = Pyxis.vincentyM(-36.8485, 174.7633, -41.2865, 174.7762);
        check("vincenty within 1 km of haversine", v > 0 && Math.abs(v - h) < 1_000);

        check("vincenty of identical points is 0", Pyxis.vincentyM(10, 20, 10, 20) == 0.0);

        Pyxis.Sample ok = new Pyxis.Sample(0L, -36.8, 174.7, 10.0, 10.0, 1.0);
        check("accepted sample returns ACCEPTED", Pyxis.checkSample(ok) == Pyxis.ACCEPTED);

        Pyxis.Sample badLat = new Pyxis.Sample(0L, 91.0, 0.0, 0.0, 0.0, 0.0);
        check("latitude 91 returns LatRange (2)", Pyxis.checkSample(badLat) == 2);

        Pyxis.Sample fast = new Pyxis.Sample(0L, 0.0, 0.0, 0.0, 91.0, 0.0);
        check("speed 91 returns Speed (5)", Pyxis.checkSample(fast) == 5);

        check("null sample returns ERR_NULL", Pyxis.checkSample(null) == Pyxis.ERR_NULL);

        check("transition with null prev checks next only",
                Pyxis.checkTransition(null, ok) == Pyxis.ACCEPTED);

        Pyxis.Sample next = new Pyxis.Sample(1000L, -36.8, 174.7001, 10.0, 10.0, 1.0);
        check("valid transition returns ACCEPTED",
                Pyxis.checkTransition(ok, next) == Pyxis.ACCEPTED);

        Pyxis.Sample earlier = new Pyxis.Sample(-5L, -36.8, 174.7001, 10.0, 10.0, 1.0);
        check("timestamp going backwards returns TimeNotIncreasing (7)",
                Pyxis.checkTransition(ok, earlier) == 7);

        Pyxis.Sample jump = new Pyxis.Sample(1000L, 0.0, 1.0, 10.0, 10.0, 1.0);
        check("111 km jump in 1 s returns ImpliedSpeed (9)",
                Pyxis.checkTransition(new Pyxis.Sample(0L, 0.0, 0.0, 10.0, 10.0, 1.0), jump) == 9);

        check("null next returns ERR_NULL", Pyxis.checkTransition(ok, null) == Pyxis.ERR_NULL);

        // Mock source through the validator: every 30th fix is a 0.5 degree jump.
        Validator validator = new Validator();
        MockGnssSource source = new MockGnssSource(30, 0L);
        for (int i = 0; i < 90; i++) {
            validator.accept(source.next());
        }
        check("mock track: 87 of 90 fixes accepted", validator.accepted() == 87);
        check("mock track: 3 injected jumps rejected as ImpliedSpeed (9)",
                validator.rejected() == 3 && validator.reasonCount(9) == 3);

        // The same track fused with the mock IMU, as the service does it.
        Validator fused = new Validator();
        MockGnssSource fusedGnss = new MockGnssSource(30, 0L);
        MockImuSource fusedImu = new MockImuSource(0L);
        for (int i = 0; i < 90; i++) {
            fused.accept(fusedImu.next().applyTo(fusedGnss.next()));
        }
        check("mock track with IMU: 87 accepted, 3 jumps rejected as ImpliedSpeed (9)",
                fused.accepted() == 87 && fused.reasonCount(9) == 3);

        // The profile: speed stays within 10 to 25 m/s, returns to 10 at each 30 s cycle end,
        // and the IMU reports the acceleration of the step that produced each speed.
        boolean speedInRange = true;
        for (long s = 0; s <= 90; s++) {
            double speed = MockTrack.speedAt(s);
            speedInRange &= speed >= 10.0 - 1e-9 && speed <= 25.0 + 1e-9;
        }
        check("mock profile: speed stays between 10 and 25 m/s", speedInRange);
        check("mock profile: speed returns to 10 m/s after each 30 s cycle",
                Math.abs(MockTrack.speedAt(30) - 10.0) < 1e-9 && Math.abs(MockTrack.speedAt(60) - 10.0) < 1e-9);
        check("mock profile: speed rises by 15 m/s over the first 10 s",
                Math.abs(MockTrack.speedAt(10) - 25.0) < 1e-9);
        boolean imuMatches = true;
        for (long s = 1; s <= 90; s++) {
            imuMatches &= Math.abs(MockTrack.speedAt(s) - MockTrack.speedAt(s - 1) - MockTrack.accelAt(s)) < 1e-9;
        }
        check("mock profile: each IMU acceleration matches the speed change it produced", imuMatches);

        // A rejected fix must not become the baseline: the next good fix is still accepted.
        Validator after = new Validator();
        after.accept(ok);
        after.accept(new Pyxis.Sample(1000L, 0.0, 1.0, 10.0, 10.0, 1.0));   // rejected jump
        check("rejected fix does not move the baseline",
                after.accept(next) == Pyxis.ACCEPTED);

        // Enrolment stub: the registry line matches the device id and key, and the file is replaced.
        SoftwareSigner enrolSigner = new SoftwareSigner();
        String line = Enrolment.registryLine(enrolSigner);
        String expectedId = TelemetryPayload.deviceIdFor(enrolSigner);
        check("enrolment line is the device id, two spaces, and the 64-hex public key",
                line.equals(expectedId + "  " + Enrolment.hex(enrolSigner.publicKey()))
                        && line.substring(expectedId.length() + 2).matches("[0-9a-f]{64}"));
        File enrolDir = new File(scratchDir, "enrol");
        Enrolment.writeRequest(enrolDir, enrolSigner);
        File written = Enrolment.writeRequest(enrolDir, enrolSigner);
        String body = new String(Files.readAllBytes(written.toPath()), StandardCharsets.US_ASCII);
        check("enrolment request file holds the registry line once",
                body.split("\n").length == 3 && body.contains("\n" + line + "\n"));
        check("no temporary enrolment file is left behind",
                !new File(enrolDir, Enrolment.REQUEST_FILE_NAME + ".tmp").exists());

        failures += OfflineLogCheck.run(scratchDir);
        failures += UtpCheck.run(signer, scratchDir);
        return failures;
    }

    private static void check(String name, boolean passed) {
        System.out.println((passed ? "PASS  " : "FAIL  ") + name);
        if (!passed) {
            failures++;
        }
    }
}
