# syntax=docker/dockerfile:1
#
# The deployed app (US-1, ADR-0007): the static musl server binary on Alpine,
# which adds a shell and the sqlite3 CLI for looking at the volume, and the
# single-page app's bundle beside it (ADR-0006). Built by
# `scripts/deploy.sh` on Fly's remote builder, so the notebook needs none of
# the toolchain below.

# ── Build ────────────────────────────────────────────────────────────────────
# The Rust version is pinned here and bumped deliberately; development floats
# on `stable`. RUSTUP_TOOLCHAIN outranks rust-toolchain.toml, which would
# otherwise fetch whatever stable is today. `musl-tools` is for the C inside
# the musl binary: the bundled SQLite. Debian, not Alpine: the prebuilt `dx`
# links against glibc.
FROM rust:1.100.1-slim-trixie AS build
ENV RUSTUP_TOOLCHAIN=1.100.1
# Pinned together with the `dioxus` crate in crates/ui, and must match it.
ARG DX_VERSION=0.7.10

RUN apt-get update \
 && apt-get install -y --no-install-recommends musl-tools curl ca-certificates \
 && rm -rf /var/lib/apt/lists/*
RUN rustup target add x86_64-unknown-linux-musl wasm32-unknown-unknown

# The checksum-verified release of `dx`, which builds the single-page app.
RUN set -eu; \
    base="https://github.com/DioxusLabs/dioxus/releases/download/v${DX_VERSION}"; \
    asset="dx-x86_64-unknown-linux-gnu"; \
    cd /tmp; \
    curl -fsSLO "${base}/${asset}.tar.gz"; \
    curl -fsSLO "${base}/${asset}.sha256"; \
    sha256sum --check --ignore-missing "${asset}.sha256"; \
    tar xzf "${asset}.tar.gz" -C /usr/local/bin; \
    rm "${asset}".*; \
    dx --version

# The commit being deployed and its date (US-77, US-78), from
# `scripts/deploy.sh`: `.git` stays out of the build. Both builds below read
# them, so the server and the app know the same version.
ARG MY_MONEY_COMMIT
ARG MY_MONEY_COMMIT_DATE

WORKDIR /src
COPY . .

# `target/` is a cache mount, so the binary and the app's bundle are copied
# out within the same step. The bundle's folder is emptied first: `dx` keeps
# earlier content-hashed files in it, which would ship along.
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    set -eu; \
    rm -rf target/dx/my-money-ui; \
    (cd crates/ui && dx build --release --platform web); \
    cargo build --release --locked --target x86_64-unknown-linux-musl --bin my-money; \
    mkdir -p /out; \
    cp target/x86_64-unknown-linux-musl/release/my-money /out/; \
    cp -r target/dx/my-money-ui/release/web/public /out/spa

# ── Run ──────────────────────────────────────────────────────────────────────
FROM alpine:3.24
RUN apk add --no-cache sqlite

COPY --from=build /out/ /app/
ENV PATH="/app:${PATH}" \
    MY_MONEY_BIND_ADDR=0.0.0.0:3000 \
    MY_MONEY_DATA_DIR=/data \
    MY_MONEY_SPA_DIR=/app/spa
EXPOSE 3000
CMD ["/app/my-money"]
