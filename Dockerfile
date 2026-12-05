# SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
# SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

# Bageo agent in a container (optional; the start scripts run it
# without Docker). Build from the repository root:
#
#   docker compose up -d --build
#
# A container cannot see USB phones unless you pass the USB bus through, so
# USB_BRIDGE is off here by default. Pair phones by IP address instead: in the
# web console open System -> "Pair a phone by IP address" -> "Get a pairing
# code", then in the Bageo app tap "Connect by IP address" and enter this
# host's IP and the code. Phones use the console's port (8787, or the host
# port you map to it), so no other port is needed. Running the agent directly
# on the computer the phones are plugged into also works.
# Base images are pinned by digest (multi-platform index); update tag and digest together.
FROM rust:1.100.1-bookworm@sha256:49b7b30d7c9511319995d1d5f6ad7a1859588064d6d8cb67dac487c548d71d86 AS builder
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY crates ./crates
# The agent builds the desktop program's English texts into itself.
COPY desktop/ui/i18n.json ./desktop/ui/i18n.json
# A low default keeps small hosts out of memory trouble; raise it with
#   docker compose build --build-arg CARGO_BUILD_JOBS=4
ARG CARGO_BUILD_JOBS=2
ENV CARGO_BUILD_JOBS=${CARGO_BUILD_JOBS}
# The commit this image is built from (the image build has no .git), shown by /health:
#   docker build --build-arg BAGEO_BUILD_ID=$(git rev-parse --short=7 HEAD) .
ARG BAGEO_BUILD_ID=
ENV BAGEO_BUILD_ID=${BAGEO_BUILD_ID}
# 1 (the default) for an image to publish: the build then needs both backup
# public keys (BACKUP_KEYS in crates/agent/src/pack_update.rs), whichever
# workflow builds it. A build that is not published passes 0.
ARG BAGEO_RELEASE_BUILD=1
ENV RUSTFLAGS="--remap-path-prefix=/src=/bageo --remap-path-prefix=/usr/local/cargo=/cargo"
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/usr/local/cargo/git \
    --mount=type=cache,target=/src/target \
    cargo build --release -p agent \
    && cp /src/target/release/agent /usr/local/bin/agent

# Only English (US) voices go in the image; the other voices are downloaded
# when they are needed. scripts/bundle-assets.sh holds that rule for every package.
FROM debian:bookworm-slim@sha256:e67eeead736ff7bbe258ef088bff683635c561b1fcfefad0806c1df4ab49ce0e AS assets
COPY scripts/bundle-assets.sh /tmp/bundle-assets.sh
COPY assets /tmp/assets
RUN sh /tmp/bundle-assets.sh copy /tmp/assets /out/assets

FROM debian:bookworm-slim@sha256:e67eeead736ff7bbe258ef088bff683635c561b1fcfefad0806c1df4ab49ce0e
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates curl tzdata \
    && rm -rf /var/lib/apt/lists/*
# The agent runs as this user (scripts/docker-entrypoint.sh); a new data volume
# starts out owned by it.
RUN groupadd --system --gid 10001 bageo \
    && useradd --system --uid 10001 --gid bageo --home-dir /data/calls --no-create-home \
        --shell /usr/sbin/nologin bageo \
    && mkdir -p /data/calls \
    && chown bageo:bageo /data/calls
WORKDIR /app
COPY --from=builder /usr/local/bin/agent /usr/local/bin/agent
COPY --from=assets /out/assets /app/assets
COPY --chmod=0755 scripts/docker-entrypoint.sh /usr/local/bin/docker-entrypoint.sh

ENV AGENT_HOST=0.0.0.0 \
    AGENT_PORT=8787 \
    ASSETS_DIR=/app/assets \
    CALLS_DATA_DIR=/data/calls \
    USB_BRIDGE=off
VOLUME ["/data/calls"]
EXPOSE 8787

HEALTHCHECK --interval=30s --timeout=5s --start-period=20s --retries=3 \
    CMD curl -fsS -o /dev/null http://127.0.0.1:8787/health || exit 1

ENTRYPOINT ["/usr/local/bin/docker-entrypoint.sh"]
CMD ["agent"]
