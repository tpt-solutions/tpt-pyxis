# What tpt-crypto needs to change for pyxis TLS

Written for: the people who own `tpt-crypto` and `tpt-crypto-rustls`, and for the pyxis
maintainers deciding when TLS (S2, decision D10) can go in.

Status on 2026-12-16:

- None of the six crates (`tpt-crypto`, `tpt-crypto-sig`, `tpt-crypto-curve`, `tpt-crypto-hash`,
  `tpt-crypto-aead`, `tpt-crypto-rustls`) is on crates.io. The sparse index returns 404 for each.
- No local checkout was found under `C:\Programming\2 WIP`.
- So nothing below was checked against source. It is what pyxis needs, from the todo list, the
  licensing record and the security review. Each item should be confirmed against the crates
  once they are available.

## Blocking: pyxis cannot turn on TLS until these hold

1. **Published, from a source our policy allows.** `deny.toml` allows only the crates.io registry
   (`unknown-git = "deny"`). Either publish to crates.io, or make an explicit policy decision to
   allow another registry. Pinning a git revision is not allowed without that decision.

2. **Licence fits our policy.** Each crate in the TLS chain must be `MIT OR Apache-2.0` (the MIT
   clause is what we accept), or a licence already on our allow list. `deny.toml` denies
   Apache-2.0 alone. The tpt-crypto `deny.toml` allows Apache-2.0 alone, so it does not match our
   policy. Every transitive dependency must also pass `cargo deny check`. Record the result in
   `docs/licensing.md`.

3. **Server-side handshake in `tpt-crypto-rustls`.** Today the crate is client-only (todo, O4).
   pyxis is the server. It needs a `ServerConfig`-style path that accepts connections, using a
   certificate chain and private key loaded from PEM files.

4. **TLS 1.2 minimum, TLS 1.3 preferred.** The provider must refuse TLS 1.0 and 1.1. It should
   offer only AEAD suites with forward secrecy:
   - TLS 1.3: `TLS_AES_128_GCM_SHA256` and `TLS_CHACHA20_POLY1305_SHA256`.
   - TLS 1.2: ECDHE with AES-GCM or ChaCha20-Poly1305 only. No RSA key exchange, no CBC.
   - Key exchange: X25519. P-256 is needed for interop with clients that do not offer X25519.
   - Server signatures: Ed25519 and ECDSA P-256 at least. RSA-PSS if the certificate is RSA.

5. **Randomness from the operating system.** Session keys and nonces must come from the OS CSPRNG,
   and the source must be documented. Failure to read it must be an error, not a fallback.

6. **Audit.** The todo requires an external audit before any production traffic. Both READMEs
   describe the code as unaudited reference code. Until an audit is done, pyxis may run TLS on a
   private network, which is no worse than plain WebSocket, and must not claim it is secure
   against an active attacker.

## Needed for pyxis to build and run

7. **Rust 1.75 or newer.** The pyxis workspace sets `rust-version = "1.75"`. Dependencies that need
   a newer compiler break the build for us.

8. **Test vectors and interop.** Known-answer tests for each primitive (RFC 8446 and RFC 7748 at
   least), and a handshake test against a standard client. The handshake test should be a
   regular test in the repository.

9. **Constant time, stated and tested.** Secret-dependent operations (scalar multiplication,
   tag comparison, padding checks) must be documented as constant time, and the claim tested if
   possible. Private keys should be zeroed on drop.

10. **A minimal feature set.** Our policy prefers few dependencies. Ideally the provider has no
    dependency beyond the audited primitives, and cargo features let us drop unused algorithms.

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
