# Copyright (c) 2026 TPT Solutions
# SPDX-License-Identifier: MIT OR Apache-2.0
#
# pyxis-ingest image. Build from the repository root. tpt-crypto and tpt-crypto-rustls are
# fetched from git at their pinned revisions, so no sibling checkout is needed:
#
#   docker build -t pyxis-ingest .
#
# The image runs with TLS only: it needs a certificate and key mounted (see docs/runbook.md).
# Use --plain only on a private network, and never in this image's default command.

FROM rust:1-bookworm AS build
WORKDIR /src
COPY . .
RUN cargo build --release --locked -p pyxis-ingest

FROM debian:bookworm-slim
RUN useradd --system --uid 10001 --home-dir /var/lib/pyxis --shell /usr/sbin/nologin pyxis \
    && mkdir -p /var/lib/pyxis/data /etc/pyxis-tls \
    && chown -R pyxis:pyxis /var/lib/pyxis
COPY --from=build /src/target/release/pyxis-ingest /usr/local/bin/pyxis-ingest
USER pyxis
WORKDIR /var/lib/pyxis
# Broker log (durable, fsync per record) and the device registry.
VOLUME ["/var/lib/pyxis/data"]
EXPOSE 8443
# Mount the certificate chain and PKCS#8 key read-only under /etc/pyxis-tls, and the registry at
# /etc/pyxis/devices.txt. The registry must not be writable by group or other users (S8).
ENTRYPOINT ["pyxis-ingest"]
CMD ["--listen", "0.0.0.0:8443", "--broker", "/var/lib/pyxis/data/broker", "--registry", "/etc/pyxis/devices.txt", "--cert", "/etc/pyxis-tls/cert.pem", "--key", "/etc/pyxis-tls/key.pem"]
