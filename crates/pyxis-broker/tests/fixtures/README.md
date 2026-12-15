# TLS test fixtures

Copied from `pyxis-ingest/tests/fixtures`, which were copied from `tpt-crypto-rustls/tests/fixtures`.
They are test-only. The keys are not secrets and must never be used outside tests.

| File | Contents |
|---|---|
| `ca_p256.pem` | ECDSA P-256 certificate authority that issued the leaf certificate. Used as the client's trust root in tests. |
| `leaf_p256.pem` / `leaf_p256.key` | ECDSA P-256 server certificate for `localhost`, issued by `ca_p256.pem`, and its PKCS#8 private key. |

Used by `tests/net_tls.rs`. The RSA fixtures live only in `pyxis-ingest`, where a test checks that
RSA keys are refused.
