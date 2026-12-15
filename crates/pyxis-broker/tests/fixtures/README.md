# TLS test fixtures

Copied from `pyxis-ingest/tests/fixtures`, which were copied from `tpt-crypto-rustls/tests/fixtures`
(test-only). The keys are not secrets, and must never be used outside tests.

- `leaf_p256.pem` / `leaf_p256.key`: ECDSA P-256 server certificate for `localhost`, issued by
  `ca_p256.pem`.
