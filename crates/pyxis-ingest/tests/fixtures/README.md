# TLS test fixtures

Copied from `tpt-crypto-rustls/tests/fixtures`. They are test-only. The keys are not secrets and
must never be used outside tests.

| File | Contents |
|---|---|
| `ca_p256.pem` | ECDSA P-256 certificate authority that issued the P-256 leaf. Used as the client's trust root in tests. |
| `leaf_p256.pem` / `leaf_p256.key` | ECDSA P-256 server certificate for `localhost`, issued by `ca_p256.pem`, and its PKCS#8 private key. Used by `tests/tls.rs` for the TLS listener. |
| `leaf_rsa.pem` / `leaf_rsa.key` | RSA certificate and key. Used by `tests/tls.rs` to check that RSA keys are refused at load time, because tpt-crypto cannot sign with RSA. |

The same P-256 pair is copied to `pyxis-broker/tests/fixtures` for the broker's TLS tests.
