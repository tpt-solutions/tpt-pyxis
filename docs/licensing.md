# Licensing record

Maintainer: TPT Solutions. Outbound: MIT OR Apache-2.0. Inbound policy: see [README](../README.md#licence).
Last checked: 2026-12-15. Checked with `cargo deny` against `Cargo.lock` (all features).

## Runtime dependencies

| Crate | Version | Licence | Used by | Decision |
|---|---|---|---|---|
| `libm` | 0.2.16 | MIT | pyxis-core (trig, rounding) | Accepted. Zero-dependency preference: no alternative needed. |
| `ed25519-dalek` | 3.0.0 | BSD-3-Clause | pyxis-core `sign` feature, pyxis-ingest | Accepted. See "Ed25519" below. |
| `curve25519-dalek` | 5.1.0 | BSD-3-Clause | via ed25519-dalek | Accepted. 5.1.0 fixes RUSTSEC-2026-0620. |
| `ed25519` | 3.0.0 | MIT OR Apache-2.0 | via ed25519-dalek | Accepted under the MIT clause (O1). |
| `sha2` | 0.11.3 | MIT OR Apache-2.0 | via ed25519-dalek | Accepted under the MIT clause (O1). This is the Ed25519 hash. Custom SHA-512 is not needed. |
| `digest`, `crypto-common`, `block-buffer`, `hybrid-array`, `typenum`, `generic-array`, `signature`, `subtle`, `cpufeatures`, `cfg-if`, `libc`, `fiat-crypto` | various | MIT, MIT OR Apache-2.0, or BSD | via ed25519-dalek / sha2 | Accepted. Each passes through an allowed alternative. `fiat-crypto` is "MIT OR Apache-2.0 OR BSD-1-Clause" and passes through MIT. |

pyxis-broker and pyxis-ingest take their TLS stack from the TLS section below. pyxis-testkit has no external runtime dependencies.

## Build-time only (proc macros)

These run at compile time and are not linked into any artefact.

| Crate | Licence | Status |
|---|---|---|
| `curve25519-dalek-derive`, `syn`, `quote`, `proc-macro2`, `rustc_version`, `semver`, `version_check` | MIT or MIT OR Apache-2.0 | Accepted under the MIT clause. |
| `unicode-ident` 1.0.27 | `(MIT OR Apache-2.0) AND Unicode-3.0` | Accepted (O5). Unicode-3.0 added to the allow list. |

## Decision: Unicode-3.0 accepted (O5)

Resolved 2026-12-16 by following the recommendation: Unicode-3.0 is added to the allow list in `deny.toml`. It is a permissive licence, and `unicode-ident` is build-time only. The record below is kept for the reasoning.

`unicode-ident` is pulled in by `proc-macro2` through `curve25519-dalek-derive`. The licence
expression is `(MIT OR Apache-2.0) AND Unicode-3.0`. Unicode-3.0 is permissive, but it is not in
the inbound list in todo.md or spec section 5. Options:

1. Add Unicode-3.0 to the inbound allow list in `deny.toml` and todo.md. This is the least disruptive.
2. Remove the Ed25519 dependency (not recommended, since the signing design depends on it).

Until this is decided, `cargo deny check licenses` fails and the CI licence step is red.
Advisory, bans and source checks pass.

## Ed25519 (todo 0.2)

- `tpt-crypto`, `tpt-crypto-sig`, `tpt-crypto-curve`, `tpt-crypto-hash`, `tpt-crypto-aead` and
  `tpt-crypto-rustls` are **not published on crates.io** (index returns 404 on 2026-12-15).
  They cannot be evaluated here, so the todo's stated fallback is used: `ed25519-dalek`.
- Verification uses `verify_strict`, which rejects non-canonical and small-order encodings.
- The RFC 8032 test 1 vector passes.
- Re-evaluate `tpt-crypto` once it is published and has been reviewed.

## Advisory found and fixed

`ed25519-dalek` 2.2.0 pulled in `curve25519-dalek` 4.1.3. That version is affected by
RUSTSEC-2026-0620 (AVX-512 scalar multiplication bug). The advisory covers 1.1.0 through 5.0.0
inclusive, so the fix is 5.1.0, reached through `ed25519-dalek` 3.0.0. The affected backend is
not selected in this build, but the advisory is still a blocking vulnerability for `cargo deny`.

## Earlier checks (todo 0.1)

- `tpt-math-exact` and `tpt-math-linalg-fixed` 0.2.0: MIT OR Apache-2.0, with dependencies
  num-bigint, num-integer, num-traits and tpt-math-numeric. Checked on crates.io metadata 2026-12-15.
  Still to do: confirm the LICENSE files in those repositories, and run cargo-deny on their resolved graph.

## Build tools and platform SDKs (O3, development only)

These may be used for development and must not ship in a runtime artefact. A CI check for that is
still to be written (there are no shipped artefacts yet).

| Tool | Licence (as I understand it; confirm before release) | Dev use | Ships? |
|---|---|---|---|
| Rust toolchain (rustc, cargo, rustfmt, clippy) | MIT OR Apache-2.0 | Yes | No |
| cargo-deny | MIT OR Apache-2.0 | Yes (CI) | No |
| Gradle | Apache-2.0 | Planned (Android) | No |
| Android SDK / NDK | Android SDK licence terms (not Apache-2.0) | Planned (Android) | No |
| Xcode and Apple SDKs | Apple proprietary terms | Planned (iOS) | No |

The licence column is recorded from general knowledge, not from the licence texts. The maintainer
needs to confirm it against the actual texts before the Android and iOS work starts.

## TLS (todo Phase 1)

rustls is used, with the tpt-crypto provider from `tpt-crypto-rustls`. nginx was removed from the
plan. The provider is **not audited**. Decisions taken on 2026-12-16 following the recommendations
in `docs/tpt-crypto-requirements.md`:

- **ISC accepted** (added to the allow list). `rustls-webpki` is ISC only, and `rustls` is
  `Apache-2.0 OR ISC OR MIT`, which passes through its MIT clause. ISC is as permissive as MIT.
- **Git source for tpt-crypto allowed**, pinned by revision (`73facaa`, tip of `tpt-crypto`
  `master`). `deny.toml` `allow-git` lists only `https://github.com/tpt-solutions/tpt-crypto`. The
  pin is revisited when `tpt-crypto` is published.
- **MSRV raised to 1.84** (`rust-version` in the workspace), because `tpt-crypto` and
  `tpt-crypto-rustls` require it.

TLS dependency chain for `pyxis-ingest`: `rustls` 0.23 (default features off, so no ring or
aws-lc), `tpt-crypto-rustls` (git dependency pinned to `05f822a`, the tip of its pushed `master`), and through it `tpt-crypto` crates (git), `rsa` 0.10
(verification only), `sha2` 0.11, `getrandom`. All pass `cargo deny` under this policy.

`pyxis-broker` has the same TLS dependencies, because its TCP front end can run over TLS. `pyxis-ingest` reaches them through `pyxis-broker::tls`.

**Audit skipped (owner decision, 2026-12-16).** The external audit of `tpt-crypto` and
`tpt-crypto-rustls` is not being done. The project owner has decided to use the TLS stack in
production anyway. This is an accepted risk, not a finding that the code is safe. The
`tpt-crypto` README says its code is reference material only.

Dev-only dependencies of `tpt-crypto-rustls` (`rustls-rustcrypto` and its older advisories) are
not in pyxis's graph, because dependencies of dependencies do not pull in their dev-dependencies.
