/*
 * Copyright (c) 2026 TPT Solutions
 * SPDX-License-Identifier: MIT OR Apache-2.0
 *
 * tpt-pyxis C ABI (hand-written). Implemented by pyxis-core with the `ffi` feature.
 * tests in crates/pyxis-core/tests/ffi_header.rs check that this header matches the Rust exports.
 * ABI version 3.
 */
#ifndef PYXIS_H
#define PYXIS_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* One telemetry sample. Field order and types must match the Rust struct. */
typedef struct PyxisSample {
    int64_t timestamp_ms; /* UTC milliseconds */
    double lat;           /* degrees */
    double lon;           /* degrees */
    double alt_m;         /* metres */
    double speed_ms;      /* m/s */
    double accel_ms2;     /* m/s^2 */
} PyxisSample;

/* One UTP document without its signature. Field order and types must match the Rust struct. */
typedef struct PyxisUtp {
    const char *device_id; /* NUL-terminated, 1 to 64 characters from [A-Za-z0-9_:-] */
    int32_t device_type;   /* 0 = mobile_ios, 1 = mobile_android, 2 = esp32_tracker */
    int64_t timestamp_utc; /* UTC milliseconds */
    double lat;            /* degrees */
    double lon;            /* degrees */
    double alt_m;          /* metres */
    double hdop;           /* horizontal dilution of precision */
    double speed_ms;       /* m/s */
    double heading_deg;    /* degrees true */
    double accel_ms2;      /* m/s^2 */
    int32_t qf_lra_passed; /* non-zero if the device's own QF_LRA checks passed */
    double spoofing_risk_score; /* [0, 1] */
} PyxisUtp;

/* Reason codes returned by the check functions. 0 means accepted. */
#define PYXIS_ACCEPTED 0
#define PYXIS_ERR_NULL (-1)

/* Error codes returned by the UTP functions. A non-negative return is a byte count. */
#define PYXIS_UTP_ERR_NULL (-1)
#define PYXIS_UTP_ERR_BUFFER_FULL (-3)
#define PYXIS_UTP_ERR_INVALID (-4)

/* Length of the signature hex string passed to pyxis_utp_encode_signed. */
#define PYXIS_SIGNATURE_HEX_LEN 128

uint32_t pyxis_abi_version(void);

double pyxis_haversine_m(double lat1, double lon1, double lat2, double lon2);

/* Returns a negative value if the iteration does not converge. */
double pyxis_vincenty_m(double lat1, double lon1, double lat2, double lon2);

/* Single-sample QF_LRA checks with the default limits. */
int32_t pyxis_check_sample(const PyxisSample *sample);

/* Transition checks. prev may be NULL. */
int32_t pyxis_check_transition(const PyxisSample *prev, const PyxisSample *next);

/* Canonical bytes to sign (the document without its signature member). */
int32_t pyxis_utp_signing_input(const PyxisUtp *u, uint8_t *out, size_t cap);

/* Signed UTP JSON document. signature_hex points to PYXIS_SIGNATURE_HEX_LEN lowercase hex chars. */
int32_t pyxis_utp_encode_signed(const PyxisUtp *u, const uint8_t *signature_hex,
                                uint8_t *out, size_t cap);

/* Ed25519 (RFC 8032). Seeds and keys are 32 bytes, signatures 64. Return 0 on success. */
int32_t pyxis_ed25519_public_key(const uint8_t *seed, uint8_t *out_public);
int32_t pyxis_ed25519_sign(const uint8_t *seed, const uint8_t *msg, size_t msg_len, uint8_t *out_sig);
/* Strict verification. Returns 1 if valid, 0 if not. */
int32_t pyxis_ed25519_verify(const uint8_t *public_key, const uint8_t *msg, size_t msg_len,
                             const uint8_t *sig);

#ifdef __cplusplus
}
#endif

#endif /* PYXIS_H */
