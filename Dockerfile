# Copyright (c) 2026 TPT Solutions
# SPDX-License-Identifier: MIT OR Apache-2.0
#
# pyxis-ingest image. Build from the repository root:
#   docker build -t pyxis-ingest .
#
# Plain WebSocket only: TLS is not implemented yet (S2, decision D10). Run the container on a
# private network and do not publish port 8443 to untrusted networks.

FROM rust:1-bookworm AS build
WORKDIR /src
COPY . .
RUN cargo build --release --locked -p pyxis-ingest

FROM debian:bookworm-slim
RUN useradd --system --uid 10001 --home-dir /var/lib/pyxis --shell /usr/sbin/nologin pyxis \
    && mkdir -p /var/lib/pyxis/data /etc/pyxis \
    && chown -R pyxis:pyxis /var/lib/pyxis
COPY --from=build /src/target/release/pyxis-ingest /usr/local/bin/pyxis-ingest
USER pyxis
WORKDIR /var/lib/pyxis
# Broker log (durable, fsync per record) and the device registry.
VOLUME ["/var/lib/pyxis/data"]
EXPOSE 8443
# The registry is mounted read-only at /etc/pyxis. The file must not be writable by group or
# other users (S8); the ingest refuses to start otherwise. See docs/runbook.md for Docker Desktop.
ENTRYPOINT ["pyxis-ingest"]
CMD ["--listen", "0.0.0.0:8443", "--broker", "/var/lib/pyxis/data/broker", "--registry", "/etc/pyxis/devices.txt"]
