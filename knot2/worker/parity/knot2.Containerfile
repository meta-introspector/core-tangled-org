# knot2/Containerfile for parity runs: same sources, but without fat lto, whose
# final link doesn't fit next to a running localinfra stack, and with cargo
# caches so a rebuild after a change is quick. responses don't depend on either.
FROM docker.io/library/rust:1.96-slim-trixie AS builder
RUN apt-get update && apt-get install -y --no-install-recommends \
      ca-certificates build-essential cmake perl pkg-config clang mold \
    && rm -rf /var/lib/apt/lists/*
ENV RUSTFLAGS="-C linker=clang -C link-arg=-fuse-ld=mold" \
    CARGO_PROFILE_RELEASE_LTO=off \
    CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16
WORKDIR /src
COPY Cargo.toml Cargo.lock rust-toolchain.toml ./
COPY crates ./crates
COPY bobbin/crates ./bobbin/crates
COPY shuttle ./shuttle
COPY lexicons ./lexicons
COPY knot2/lexicons ./knot2/lexicons
COPY knot2/crates ./knot2/crates
COPY knot2/third_party ./knot2/third_party
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target,id=knot2-parity-target \
    cargo build --release --package knot-server && \
    cp target/release/knot-server /usr/local/bin/knot-server

# the pinned distroless digest is amd64-only
FROM docker.io/library/debian:trixie-slim
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/*
COPY --from=builder /usr/local/bin/knot-server /usr/local/bin/knot-server
EXPOSE 5555 2222
ENTRYPOINT ["/usr/local/bin/knot-server"]
CMD ["/etc/knot/config.toml"]
