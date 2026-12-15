# What tpt-crypto needs to change for pyxis TLS

Written for: the people who own `tpt-crypto` and `tpt-crypto-rustls`, and for the pyxis
maintainers deciding when TLS (S2, decision D10) can go in.

Status on 2026-12-16 (updated after the local clones were available):

- None of the crates is on crates.io. The sparse index returns 404 for each.
- `tpt-crypto` is cloned at `C:\Programming\2 WIP\tpt-crypto` (`master` at `73facaa`, the same
  as GitHub). `tpt-crypto-rustls` is cloned at `C:\Programming\2 WIP\tpt-crypto-rustls`.
- The tpt-crypto baseline passes: `cargo test --workspace --all-features`, 94 tests, 0 failed.
- Against pyxis's `deny.toml`, the tpt-crypto core crates pass the licence check. The failures
  come from `tpt-crypto-examples`, which pulls in rustls (ISC).
- Server-side TLS now exists in `tpt-crypto-rustls` (branch `server-signing`, commit `05f822a`),
  for Ed25519, P-256 and P-384 keys. Items 3 and 4 below are done, except RSA.

## Blocking: pyxis cannot turn on TLS until these hold

1. **Published, or an allowed source. Decided 2026-12-16: git source allowed for `tpt-crypto`
   (`73facaa`), until publication.** Originally: `deny.toml` allows only the crates.io registry
   (`unknown-git = "deny"`). `tpt-crypto-rustls` pins `tpt-crypto` by git revision (`73facaa`).
   Either publish to crates.io, or make an explicit policy decision to allow that git source.
   Pinning a git revision is not allowed under our policy without that decision.

2. **Licence fits our policy. Decided 2026-12-16: ISC accepted.** Originally: Each crate in the TLS chain must be `MIT OR Apache-2.0` (the MIT
   clause is what we accept), or a licence already on our allow list. `deny.toml` denies
   Apache-2.0 alone. The tpt-crypto `deny.toml` allows Apache-2.0 alone, so it does not match our
   policy. Every transitive dependency must also pass `cargo deny check`. Record the result in
   `docs/licensing.md`.

3. **Server-side handshake in `tpt-crypto-rustls`.** Done on branch `server-signing`
   (commit `05f822a`): the provider loads PKCS#8 keys and signs. Not merged or published.

4. **TLS 1.2 minimum, TLS 1.3 preferred.** The provider must refuse TLS 1.0 and 1.1. It should
   offer only AEAD suites with forward secrecy. Done in the provider:
   - TLS 1.3: `TLS_AES_128_GCM_SHA256`, `TLS_AES_256_GCM_SHA384`, `TLS_CHACHA20_POLY1305_SHA256`.
   - TLS 1.2: ECDHE with AES-GCM or ChaCha20-Poly1305. No RSA key exchange, no CBC.
   - Key exchange: X25519, P-256 and P-384.
   - Server signatures: Ed25519, ECDSA P-256 and P-384. **RSA is still missing**: tpt-crypto
     verifies RSA but cannot sign, so RSA certificates are refused. Use an ECDSA or Ed25519
     certificate for pyxis, or add RSA signing to tpt-crypto-sig.

5. **Randomness from the operating system.** Session keys and nonces must come from the OS CSPRNG,
   and the source must be documented. Failure to read it must be an error, not a fallback.

6. **Audit.** The todo requires an external audit before any production traffic. Both READMEs
   describe the code as unaudited reference code. Until an audit is done, pyxis may run TLS on a
   private network, which is no worse than plain WebSocket, and must not claim it is secure
   against an active attacker.

## Needed for pyxis to build and run

7. **Rust version. Decided 2026-12-16: pyxis MSRV raised to 1.84.** The pyxis workspace now sets
   `rust-version = "1.84"`, matching tpt-crypto and tpt-crypto-rustls.

8. **Test vectors and interop.** Known-answer tests for each primitive (RFC 8446 and RFC 7748 at
   least), and a handshake test against a standard client. The handshake test should be a
   regular test in the repository.

9. **Constant time, stated and tested.** Secret-dependent operations (scalar multiplication,
   tag comparison, padding checks) must be documented as constant time, and the claim tested if
   possible. Private keys should be zeroed on drop.

10. **A minimal feature set.** Our policy prefers few dependencies. Ideally the provider has no
    dependency beyond the audited primitives, and cargo features let us drop unused algorithms.

## What changed in tpt-crypto itself

Nothing in `tpt-crypto` had to change for the server work. The Ed25519, ECDSA and PKCS#8 APIs
were already at its `master`. The rustls adapter pinned an older revision (`8b73d9b`), which
predated the key encodings. Its pin is now `73facaa`.

## Still needed from the tpt-crypto side

- Publishing to crates.io, or an agreed git-source policy (item 1).
- RSA signing in `tpt-crypto-sig`, only if RSA server certificates are required (item 4).
- The external audit (item 6). Nothing in the code can replace it.

## What pyxis will change when these land

- Add the crates as dependencies, with the licence and dependency chain recorded in
  `docs/licensing.md` (todo item).
- Add `--cert` and `--key` flags to `pyxis-ingest`. Refuse to start without them unless an
  explicit `--insecure-plain` flag is given (none exists yet).
- Wrap accepted sockets in the TLS stream in `pyxis-ingest/src/server.rs` and in the broker TCP
  front end in `pyxis-broker/src/net.rs`. Both currently use `TcpStream` directly.
- Set HSTS on the HTTP upgrade path (todo item). It only has meaning over TLS.
- Update `docs/runbook.md` and `docs/security-review.md` (S2 becomes fixed, or partly fixed,
  pending the audit).
- Add an integration test that connects with TLS and checks that a TLS 1.0 or 1.1 handshake is
  refused.
