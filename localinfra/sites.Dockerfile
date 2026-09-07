# Dev image for the sites Worker, built so a clean checkout boots the
# `sites-worker` compose profile (sites/build/ is gitignored).
FROM rust:1.84 AS build
WORKDIR /src
COPY sites/Cargo.toml sites/Cargo.lock ./
COPY sites/src ./src
RUN rustup target add wasm32-unknown-unknown \
    && cargo install worker-build --version 0.7.4 --locked \
    && worker-build --release
RUN mkdir -p /out && cp -r build /out/build

FROM node:24-alpine AS runtime
RUN npm install -g wrangler@4
WORKDIR /sites
COPY --from=build /out/build ./build
COPY sites/wrangler.dev.toml ./wrangler.dev.toml
COPY sites/migrations ./migrations
EXPOSE 8787
CMD ["sh", "-c", "wrangler d1 migrations apply tangled-sites --local --config /sites/wrangler.dev.toml && exec wrangler dev --local --config /sites/wrangler.dev.toml --port 8787 --ip 0.0.0.0"]