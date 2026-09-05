# syntax=docker/dockerfile:1

FROM rust:1.97-bookworm AS builder
WORKDIR /source

COPY Cargo.toml Cargo.lock ./
COPY rust ./rust
RUN cargo build --locked --release -p botfarm-server --bin botfarm-server \
    && install -Dm755 target/release/botfarm-server /out/botfarm-server

FROM debian:bookworm-slim AS runtime
RUN apt-get update \
    && apt-get install --yes --no-install-recommends ca-certificates libsqlite3-0 \
    && rm -rf /var/lib/apt/lists/*

COPY --from=builder /out/botfarm-server /usr/local/bin/botfarm-server
COPY scripts/railway-entrypoint.sh /usr/local/bin/railway-entrypoint
COPY client/public/assets /opt/botfarm/public/assets

RUN chmod 0755 /usr/local/bin/railway-entrypoint

ENV BOTFARM_PUBLIC_DIR=/opt/botfarm/public
EXPOSE 8080
ENTRYPOINT ["/usr/local/bin/railway-entrypoint"]
