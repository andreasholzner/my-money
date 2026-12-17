# syntax=docker/dockerfile:1
#
# The deployed app (US-1, ADR-0007): the static musl server binary on Alpine,
# which adds a shell and the sqlite3 CLI for looking at the volume. Built by
# `scripts/deploy.sh` on Fly's remote builder, so the notebook needs none of
# the toolchain below.

# ── Build ────────────────────────────────────────────────────────────────────
# The Rust version is pinned here and bumped deliberately; development floats
# on `stable`. RUSTUP_TOOLCHAIN outranks rust-toolchain.toml, which would
# otherwise fetch whatever stable is today. `musl-tools` is for the C inside
# the musl binary: the bundled SQLite.
FROM rust:1.100.1-slim-trixie AS build
ENV RUSTUP_TOOLCHAIN=1.100.1

RUN apt-get update \
 && apt-get install -y --no-install-recommends musl-tools \
 && rm -rf /var/lib/apt/lists/*
RUN rustup target add x86_64-unknown-linux-musl

WORKDIR /src
COPY . .

# `target/` is a cache mount, so the binary is copied out within the same step.
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    cargo build --release --locked --target x86_64-unknown-linux-musl --bin my-money \
 && mkdir -p /out \
 && cp target/x86_64-unknown-linux-musl/release/my-money /out/

# ── Run ──────────────────────────────────────────────────────────────────────
FROM alpine:3.24
RUN apk add --no-cache sqlite

COPY --from=build /out/ /app/
ENV PATH="/app:${PATH}" \
    MY_MONEY_BIND_ADDR=0.0.0.0:3000 \
    MY_MONEY_DATA_DIR=/data
EXPOSE 3000
CMD ["/app/my-money"]
