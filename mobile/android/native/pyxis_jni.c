/*
 * Copyright (c) 2026 TPT Solutions
 * SPDX-License-Identifier: MIT OR Apache-2.0
 *
 * Hand-written JNI bridge from tpt.pyxis.Pyxis (mobile/android/java) to the pyxis C ABI
 * (mobile/include/pyxis.h). No external JNI library is used.
 *
 * Build: NDK clang, with -I <JDK or NDK jni.h dir> and -I mobile/include, as a shared library
 * named libpyxis_jni.so, linked against the pyxis-android static library for the target.
 */
#include <jni.h>
#include <stddef.h>
#include <stdint.h>

#include "pyxis.h"

#define PYXIS_JNI_FN(ret, name) JNIEXPORT ret JNICALL Java_tpt_pyxis_Pyxis_##name

/*
 * Copies the six fields of a tpt.pyxis.Pyxis.Sample into out.
 * Returns 0 on success. On failure returns -1 with a Java exception pending.
 */
static int read_sample(JNIEnv *env, jobject obj, PyxisSample *out)
{
    jclass cls = (*env)->GetObjectClass(env, obj);
    jfieldID f_ts;
    jfieldID f_lat;
    jfieldID f_lon;
    jfieldID f_alt;
    jfieldID f_speed;
    jfieldID f_accel;

    if (cls == NULL) {
        return -1;
    }
    f_ts = (*env)->GetFieldID(env, cls, "timestampMs", "J");
    f_lat = (*env)->GetFieldID(env, cls, "lat", "D");
    f_lon = (*env)->GetFieldID(env, cls, "lon", "D");
    f_alt = (*env)->GetFieldID(env, cls, "altM", "D");
    f_speed = (*env)->GetFieldID(env, cls, "speedMs", "D");
    f_accel = (*env)->GetFieldID(env, cls, "accelMs2", "D");
    (*env)->DeleteLocalRef(env, cls);

    if (!f_ts || !f_lat || !f_lon || !f_alt || !f_speed || !f_accel) {
        return -1;
    }

    out->timestamp_ms = (int64_t)(*env)->GetLongField(env, obj, f_ts);
    out->lat = (double)(*env)->GetDoubleField(env, obj, f_lat);
    out->lon = (double)(*env)->GetDoubleField(env, obj, f_lon);
    out->alt_m = (double)(*env)->GetDoubleField(env, obj, f_alt);
    out->speed_ms = (double)(*env)->GetDoubleField(env, obj, f_speed);
    out->accel_ms2 = (double)(*env)->GetDoubleField(env, obj, f_accel);
    return 0;
}

/*
 * Copies the fields of a tpt.pyxis.Pyxis.Utp into out, except device_id. The Java string is
 * returned through id_out; the caller must release it with ReleaseStringUTFChars after use.
 * Returns 0 on success, -1 with a Java exception pending.
 */
static int read_utp(JNIEnv *env, jobject obj, PyxisUtp *out, jstring *id_out)
{
    jclass cls = (*env)->GetObjectClass(env, obj);
    jfieldID f_id;
    jfieldID f_type;
    jfieldID f_ts;
    jfieldID f_lat;
    jfieldID f_lon;
    jfieldID f_alt;
    jfieldID f_hdop;
    jfieldID f_speed;
    jfieldID f_heading;
    jfieldID f_accel;
    jfieldID f_qf;
    jfieldID f_spoof;

    if (cls == NULL) {
        return -1;
    }
    f_id = (*env)->GetFieldID(env, cls, "deviceId", "Ljava/lang/String;");
    f_type = (*env)->GetFieldID(env, cls, "deviceType", "I");
    f_ts = (*env)->GetFieldID(env, cls, "timestampUtc", "J");
    f_lat = (*env)->GetFieldID(env, cls, "lat", "D");
    f_lon = (*env)->GetFieldID(env, cls, "lon", "D");
    f_alt = (*env)->GetFieldID(env, cls, "altM", "D");
    f_hdop = (*env)->GetFieldID(env, cls, "hdop", "D");
    f_speed = (*env)->GetFieldID(env, cls, "speedMs", "D");
    f_heading = (*env)->GetFieldID(env, cls, "headingDeg", "D");
    f_accel = (*env)->GetFieldID(env, cls, "accelMs2", "D");
    f_qf = (*env)->GetFieldID(env, cls, "qfLraPassed", "Z");
    f_spoof = (*env)->GetFieldID(env, cls, "spoofingRiskScore", "D");
    (*env)->DeleteLocalRef(env, cls);

    if (!f_id || !f_type || !f_ts || !f_lat || !f_lon || !f_alt || !f_hdop || !f_speed ||
        !f_heading || !f_accel || !f_qf || !f_spoof) {
        return -1;
    }

    *id_out = (jstring)(*env)->GetObjectField(env, obj, f_id);
    out->device_id = NULL; /* set by the caller once the chars are pinned */
    out->device_type = (int32_t)(*env)->GetIntField(env, obj, f_type);
    out->timestamp_utc = (int64_t)(*env)->GetLongField(env, obj, f_ts);
    out->lat = (double)(*env)->GetDoubleField(env, obj, f_lat);
    out->lon = (double)(*env)->GetDoubleField(env, obj, f_lon);
    out->alt_m = (double)(*env)->GetDoubleField(env, obj, f_alt);
    out->hdop = (double)(*env)->GetDoubleField(env, obj, f_hdop);
    out->speed_ms = (double)(*env)->GetDoubleField(env, obj, f_speed);
    out->heading_deg = (double)(*env)->GetDoubleField(env, obj, f_heading);
    out->accel_ms2 = (double)(*env)->GetDoubleField(env, obj, f_accel);
    out->qf_lra_passed = (*env)->GetBooleanField(env, obj, f_qf) ? 1 : 0;
    out->spoofing_risk_score = (double)(*env)->GetDoubleField(env, obj, f_spoof);
    return 0;
}

PYXIS_JNI_FN(jint, abiVersion)(JNIEnv *env, jclass clazz)
{
    (void)env;
    (void)clazz;
    return (jint)pyxis_abi_version();
}

PYXIS_JNI_FN(jdouble, haversineM)(JNIEnv *env, jclass clazz,
                                  jdouble lat1, jdouble lon1, jdouble lat2, jdouble lon2)
{
    (void)env;
    (void)clazz;
    return (jdouble)pyxis_haversine_m(lat1, lon1, lat2, lon2);
}

PYXIS_JNI_FN(jdouble, vincentyM)(JNIEnv *env, jclass clazz,
                                 jdouble lat1, jdouble lon1, jdouble lat2, jdouble lon2)
{
    (void)env;
    (void)clazz;
    return (jdouble)pyxis_vincenty_m(lat1, lon1, lat2, lon2);
}

PYXIS_JNI_FN(jint, checkSample)(JNIEnv *env, jclass clazz, jobject sample)
{
    PyxisSample s;
    (void)clazz;

    if (sample == NULL) {
        return PYXIS_ERR_NULL;
    }
    if (read_sample(env, sample, &s) != 0) {
        /* A Java exception is pending; the JVM ignores this return value. */
        return PYXIS_ERR_NULL;
    }
    return (jint)pyxis_check_sample(&s);
}

PYXIS_JNI_FN(jint, checkTransition)(JNIEnv *env, jclass clazz, jobject prev, jobject next)
{
    PyxisSample p;
    PyxisSample n;
    (void)clazz;

    if (next == NULL) {
        return PYXIS_ERR_NULL;
    }
    if (read_sample(env, next, &n) != 0) {
        return PYXIS_ERR_NULL;
    }
    if (prev == NULL) {
        return (jint)pyxis_check_transition(NULL, &n);
    }
    if (read_sample(env, prev, &p) != 0) {
        return PYXIS_ERR_NULL;
    }
    return (jint)pyxis_check_transition(&p, &n);
}

/*
 * Signing input: writes the canonical bytes to sign into out (a Java byte[]).
 * Returns the number of bytes written, or a negative PYXIS_UTP_ERR_* code.
 */
PYXIS_JNI_FN(jint, utpSigningInputNative)(JNIEnv *env, jclass clazz, jobject utp, jbyteArray out)
{
    PyxisUtp u;
    jstring id = NULL;
    const char *chars;
    jbyte *buf;
    jsize cap;
    int32_t n;
    (void)clazz;

    if (utp == NULL || out == NULL) {
        return PYXIS_UTP_ERR_NULL;
    }
    if (read_utp(env, utp, &u, &id) != 0 || id == NULL) {
        return PYXIS_UTP_ERR_NULL;
    }
    chars = (*env)->GetStringUTFChars(env, id, NULL);
    if (chars == NULL) {
        return PYXIS_UTP_ERR_NULL;
    }
    u.device_id = chars;

    cap = (*env)->GetArrayLength(env, out);
    buf = (*env)->GetByteArrayElements(env, out, NULL);
    if (buf == NULL) {
        (*env)->ReleaseStringUTFChars(env, id, chars);
        return PYXIS_UTP_ERR_NULL;
    }
    n = pyxis_utp_signing_input(&u, (uint8_t *)buf, (size_t)cap);
    (*env)->ReleaseByteArrayElements(env, out, buf, 0);
    (*env)->ReleaseStringUTFChars(env, id, chars);
    return (jint)n;
}

/*
 * Signed document: sig is a Java byte[] of 128 ASCII lowercase hex characters. Writes the
 * signed UTP JSON to out. Returns the number of bytes written, or a negative PYXIS_UTP_ERR_* code.
 */
PYXIS_JNI_FN(jint, utpEncodeSignedNative)(JNIEnv *env, jclass clazz, jobject utp,
                                          jbyteArray sig, jbyteArray out)
{
    PyxisUtp u;
    jstring id = NULL;
    const char *chars;
    jbyte *sig_buf;
    jbyte *out_buf;
    jsize sig_len;
    jsize cap;
    int32_t n;
    (void)clazz;

    if (utp == NULL || sig == NULL || out == NULL) {
        return PYXIS_UTP_ERR_NULL;
    }
    sig_len = (*env)->GetArrayLength(env, sig);
    if (sig_len != PYXIS_SIGNATURE_HEX_LEN) {
        return PYXIS_UTP_ERR_INVALID;
    }
    if (read_utp(env, utp, &u, &id) != 0 || id == NULL) {
        return PYXIS_UTP_ERR_NULL;
    }
    chars = (*env)->GetStringUTFChars(env, id, NULL);
    if (chars == NULL) {
        return PYXIS_UTP_ERR_NULL;
    }
    u.device_id = chars;

    sig_buf = (*env)->GetByteArrayElements(env, sig, NULL);
    cap = (*env)->GetArrayLength(env, out);
    out_buf = (*env)->GetByteArrayElements(env, out, NULL);
    if (sig_buf == NULL || out_buf == NULL) {
        if (sig_buf) {
            (*env)->ReleaseByteArrayElements(env, sig, sig_buf, JNI_ABORT);
        }
        if (out_buf) {
            (*env)->ReleaseByteArrayElements(env, out, out_buf, JNI_ABORT);
        }
        (*env)->ReleaseStringUTFChars(env, id, chars);
        return PYXIS_UTP_ERR_NULL;
    }
    n = pyxis_utp_encode_signed(&u, (const uint8_t *)sig_buf, (uint8_t *)out_buf, (size_t)cap);
    (*env)->ReleaseByteArrayElements(env, sig, sig_buf, JNI_ABORT);
    (*env)->ReleaseByteArrayElements(env, out, out_buf, 0);
    (*env)->ReleaseStringUTFChars(env, id, chars);
    return (jint)n;
}

/*
 * Ed25519 helpers. Each takes Java byte arrays of the fixed sizes from RFC 8032 (32-byte seeds
 * and keys, 64-byte signatures). Input arrays are not modified. The seed is copied out of the
 * JVM heap only for the duration of the call.
 */
#define PYXIS_ED25519_KEY_LEN 32
#define PYXIS_ED25519_SIG_LEN 64

PYXIS_JNI_FN(jint, ed25519PublicKeyNative)(JNIEnv *env, jclass clazz, jbyteArray seed, jbyteArray out_pub)
{
    jbyte *s;
    jbyte *o;
    jint rc;
    (void)clazz;

    if (seed == NULL || out_pub == NULL) {
        return PYXIS_UTP_ERR_NULL;
    }
    if ((*env)->GetArrayLength(env, seed) != PYXIS_ED25519_KEY_LEN ||
        (*env)->GetArrayLength(env, out_pub) != PYXIS_ED25519_KEY_LEN) {
        return PYXIS_UTP_ERR_INVALID;
    }
    s = (*env)->GetByteArrayElements(env, seed, NULL);
    o = (*env)->GetByteArrayElements(env, out_pub, NULL);
    if (s == NULL || o == NULL) {
        if (s) {
            (*env)->ReleaseByteArrayElements(env, seed, s, JNI_ABORT);
        }
        if (o) {
            (*env)->ReleaseByteArrayElements(env, out_pub, o, JNI_ABORT);
        }
        return PYXIS_UTP_ERR_NULL;
    }
    rc = (jint)pyxis_ed25519_public_key((const uint8_t *)s, (uint8_t *)o);
    (*env)->ReleaseByteArrayElements(env, seed, s, JNI_ABORT);
    (*env)->ReleaseByteArrayElements(env, out_pub, o, 0);
    return rc;
}

PYXIS_JNI_FN(jint, ed25519SignNative)(JNIEnv *env, jclass clazz, jbyteArray seed, jbyteArray msg,
                                      jbyteArray out_sig)
{
    jbyte *s;
    jbyte *m;
    jbyte *o;
    jsize msg_len;
    jint rc;
    (void)clazz;

    if (seed == NULL || msg == NULL || out_sig == NULL) {
        return PYXIS_UTP_ERR_NULL;
    }
    if ((*env)->GetArrayLength(env, seed) != PYXIS_ED25519_KEY_LEN ||
        (*env)->GetArrayLength(env, out_sig) != PYXIS_ED25519_SIG_LEN) {
        return PYXIS_UTP_ERR_INVALID;
    }
    msg_len = (*env)->GetArrayLength(env, msg);
    s = (*env)->GetByteArrayElements(env, seed, NULL);
    m = (*env)->GetByteArrayElements(env, msg, NULL);
    o = (*env)->GetByteArrayElements(env, out_sig, NULL);
    if (s == NULL || m == NULL || o == NULL) {
        if (s) {
            (*env)->ReleaseByteArrayElements(env, seed, s, JNI_ABORT);
        }
        if (m) {
            (*env)->ReleaseByteArrayElements(env, msg, m, JNI_ABORT);
        }
        if (o) {
            (*env)->ReleaseByteArrayElements(env, out_sig, o, JNI_ABORT);
        }
        return PYXIS_UTP_ERR_NULL;
    }
    rc = (jint)pyxis_ed25519_sign((const uint8_t *)s, (const uint8_t *)m, (size_t)msg_len,
                                  (uint8_t *)o);
    (*env)->ReleaseByteArrayElements(env, seed, s, JNI_ABORT);
    (*env)->ReleaseByteArrayElements(env, msg, m, JNI_ABORT);
    (*env)->ReleaseByteArrayElements(env, out_sig, o, 0);
    return rc;
}

PYXIS_JNI_FN(jint, ed25519VerifyNative)(JNIEnv *env, jclass clazz, jbyteArray public_key,
                                        jbyteArray msg, jbyteArray sig)
{
    jbyte *k;
    jbyte *m;
    jbyte *g;
    jsize msg_len;
    jint rc;
    (void)clazz;

    if (public_key == NULL || msg == NULL || sig == NULL) {
        return PYXIS_UTP_ERR_NULL;
    }
    if ((*env)->GetArrayLength(env, public_key) != PYXIS_ED25519_KEY_LEN ||
        (*env)->GetArrayLength(env, sig) != PYXIS_ED25519_SIG_LEN) {
        return PYXIS_UTP_ERR_INVALID;
    }
    msg_len = (*env)->GetArrayLength(env, msg);
    k = (*env)->GetByteArrayElements(env, public_key, NULL);
    m = (*env)->GetByteArrayElements(env, msg, NULL);
    g = (*env)->GetByteArrayElements(env, sig, NULL);
    if (k == NULL || m == NULL || g == NULL) {
        if (k) {
            (*env)->ReleaseByteArrayElements(env, public_key, k, JNI_ABORT);
        }
        if (m) {
            (*env)->ReleaseByteArrayElements(env, msg, m, JNI_ABORT);
        }
        if (g) {
            (*env)->ReleaseByteArrayElements(env, sig, g, JNI_ABORT);
        }
        return PYXIS_UTP_ERR_NULL;
    }
    rc = (jint)pyxis_ed25519_verify((const uint8_t *)k, (const uint8_t *)m, (size_t)msg_len,
                                    (const uint8_t *)g);
    (*env)->ReleaseByteArrayElements(env, public_key, k, JNI_ABORT);
    (*env)->ReleaseByteArrayElements(env, msg, m, JNI_ABORT);
    (*env)->ReleaseByteArrayElements(env, sig, g, JNI_ABORT);
    return rc;
}
