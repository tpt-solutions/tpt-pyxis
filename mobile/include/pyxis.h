/*
 * Copyright (c) 2026 TPT Solutions
 * SPDX-License-Identifier: MIT OR Apache-2.0
 *
 * tpt-pyxis C ABI (hand-written). Implemented by pyxis-core with the `ffi` feature.
 * tests in crates/pyxis-core/tests/ffi_header.rs check that this header matches the Rust exports.
 * ABI version 1.
 */
#ifndef PYXIS_H
#define PYXIS_H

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

/* Reason codes returned by the check functions. 0 means accepted. */
#define PYXIS_ACCEPTED 0
#define PYXIS_ERR_NULL (-1)

uint32_t pyxis_abi_version(void);

double pyxis_haversine_m(double lat1, double lon1, double lat2, double lon2);

/* Returns a negative value if the iteration does not converge. */
double pyxis_vincenty_m(double lat1, double lon1, double lat2, double lon2);

/* Single-sample QF_LRA checks with the default limits. */
int32_t pyxis_check_sample(const PyxisSample *sample);

/* Transition checks. prev may be NULL. */
int32_t pyxis_check_transition(const PyxisSample *prev, const PyxisSample *next);

#ifdef __cplusplus
}
#endif

#endif /* PYXIS_H */
