# syntax=docker/dockerfile:1
# tranquil-pds isn't vendored here, so each stage fetches it via `ADD <git>`.
# debian-slim final stage (not distroless) so `wget` works for the healthcheck.
ARG TRANQUIL_REF=main

FROM node:24-trixie-slim AS frontend
ARG TRANQUIL_REF
RUN corepack enable && corepack prepare pnpm@latest --activate
ADD https://tangled.org/tranquil.farm/tranquil-pds.git#${TRANQUIL_REF} /app
WORKDIR /app/frontend
RUN pnpm install --frozen-lockfile
RUN pnpm build

FROM rust:1.96-slim-trixie AS builder
ARG TRANQUIL_REF
RUN apt-get update && apt-get install -y --no-install-recommends \
      ca-certificates pkg-config libssl-dev mold clang protobuf-compiler \
    && rm -rf /var/lib/apt/lists/*
ENV RUSTFLAGS="-C linker=clang -C link-arg=-fuse-ld=mold"
ADD https://tangled.org/tranquil.farm/tranquil-pds.git#${TRANQUIL_REF} /app
WORKDIR /app
RUN SQLX_OFFLINE=true cargo build -p tranquil-server

FROM debian:trixie-slim
RUN apt-get update && apt-get install -y --no-install-recommends \
      ca-certificates wget \
    && rm -rf /var/lib/apt/lists/*
COPY --from=builder /app/target/debug/tranquil-server /usr/local/bin/tranquil-pds
COPY --from=frontend /app/frontend/dist /var/lib/tranquil-pds/frontend
RUN mkdir -p /var/lib/tranquil-pds/blobs /var/lib/tranquil-pds/store
WORKDIR /var/lib/tranquil-pds
ENV SERVER_HOST=[::]
ENV SERVER_PORT=3000
EXPOSE 3000
ENTRYPOINT ["/usr/local/bin/tranquil-pds"]
