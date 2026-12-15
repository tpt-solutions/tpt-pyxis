# Integration path: tpt-ruc-nz

**Status:** not started. The work is in the `tpt-ruc-nz` repository, which is not part of this
workspace. This page records the path. Nothing here has been run against that repository.

## Goal (spec section 6)

`tpt-ruc-nz` stops carrying its own NMEA parser and Haversine code, and uses `pyxis-core` instead.
Its ESP32 firmware is later replaced by `pyxis-firmware` (Phase 2).

## Steps

1. **Add the dependency.** In `tpt-ruc-nz`, add `pyxis-core` by path or git. Use default features,
   which need no allocator and no signing. Add `features = ["sign"]` only if it verifies signatures.
2. **Replace the NMEA parser.** `pyxis_core::nmea::parse` gives GGA, RMC, VTG and GSA with checksum
   validation. Map the existing parser's output onto these types. Note two behaviour differences:
   - sentences without a checksum are rejected;
   - RMC two-digit years pivot at 80 (see decision D11).
3. **Replace Haversine.** Use `pyxis_core::geo::haversine_m` (spherical, R = 6 371 008.8 m). Where
   accuracy matters more than speed, use `vincenty_inverse` (WGS-84). Its test value is Geoscience
   Australia's worked example, accurate to 0.01 m.
4. **Regression test.** Add a test that runs the old and new distance code over the same
   coordinate pairs and checks that they agree within a tolerance. The tolerance must be stated
   in the test and justified in the PR. On the test pair in `geo.rs`, Haversine and Vincenty agree
   within 0.5 %. The gap depends on the pair and the latitude, so measure it on the real route
   data, do not assume it.
5. **Phase 2 follow-up.** Replace the planned ESP32 node with `pyxis-firmware` once it exists.

## Things to watch

- `pyxis-core` is `no_std`, so `tpt-ruc-nz` gets no `std` features from it. Keep any `std`-only code
  on the `tpt-ruc-nz` side.
- Fixed-precision types: `pyxis-core` uses `f64`. Check any place where `tpt-ruc-nz` relies on `f32`.
