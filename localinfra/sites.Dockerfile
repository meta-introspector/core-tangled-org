# Dev image for the sites Worker, built so a clean checkout boots the
# `sites-worker` compose profile (sites/build/ is gitignored).
# rust-toolchain.toml is not copied: this tag carries the toolchain
FROM rust:1.96.0-slim-trixie AS build

# build-essential for ring, ca-certificates for cargo
RUN apt-get update \
    && apt-get install -y --no-install-recommends build-essential ca-certificates \
    && rm -rf /var/lib/apt/lists/*

WORKDIR /src
COPY sites/Cargo.toml sites/Cargo.lock ./
# manifest-only layer: src edits reuse it
RUN rustup target add wasm32-unknown-unknown \
    && cargo install worker-build --version 0.7.4 --locked
COPY sites/src ./src
RUN worker-build --release
RUN mkdir -p /out && cp -r build /out/build

FROM node:24-slim AS runtime

# workerd reads the system trust store; slim ships none
RUN apt-get update \
  && apt-get install -y --no-install-recommends ca-certificates \
  && rm -rf /var/lib/apt/lists/*

RUN npm install -g wrangler@4
WORKDIR /sites
COPY --from=build /out/build ./build
COPY sites/wrangler.dev.toml ./wrangler.dev.toml
COPY localinfra/sites-r2-bridge ./r2-bridge
COPY sites/migrations ./migrations
EXPOSE 8787
# the bridge goes first so it owns the port; both share one local state dir
CMD ["sh", "-c", "update-ca-certificates && wrangler d1 migrations apply tangled-sites --local --config /sites/wrangler.dev.toml --persist-to /sites/.wrangler/state && exec wrangler dev --local --config /sites/r2-bridge/wrangler.toml --config /sites/wrangler.dev.toml --persist-to /sites/.wrangler/state --port 8787 --ip 0.0.0.0 --var \"SITES_LOCAL_R2_TOKEN:$SITES_LOCAL_R2_TOKEN\""]