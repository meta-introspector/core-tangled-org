# Development only. Not for production use.

FROM golang:1.26-alpine AS deps

RUN apk add --no-cache git build-base sqlite-dev

ENV CGO_ENABLED=1
ENV GOCACHE=/go/cache
ENV GOMODCACHE=/go/mod

WORKDIR /src

# the hydrant go module is its whole repo, so its rust source comes along at
# exactly the version go.mod pins. the module cache is a cache mount and never
# lands in the image, hence the copy in the same step
COPY go.mod go.sum ./
RUN --mount=type=cache,target=/go/cache \
    --mount=type=cache,target=/go/mod \
    go mod download && \
    cp -r "$(go list -m -f '{{.Dir}}' tangled.org/ptr.pet/hydrant)" /hydrant

FROM rust:1-alpine AS hydrant

RUN apk add --no-cache build-base cmake perl

COPY --from=deps /hydrant /hydrant
WORKDIR /hydrant
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/target \
    CARGO_TARGET_DIR=/target cargo build --release -p hydrant-ffi && \
    install -Dm644 /target/release/libhydrant_ffi.a /out/libhydrant_ffi.a

FROM deps AS builder

COPY --from=hydrant /out/libhydrant_ffi.a /usr/local/lib/
ENV CGO_LDFLAGS=-L/usr/local/lib

COPY . .
RUN --mount=type=cache,target=/go/cache \
    --mount=type=cache,target=/go/mod \
    go build -mod=mod -tags libsqlite3 -o /out/spindle ./cmd/spindle && \
    go build -mod=mod -tags libsqlite3 -o /out/spindle-microvm-run ./cmd/spindle-microvm-run

FROM alpine:3.24

RUN apk add --no-cache \
    bash \
    ca-certificates \
    e2fsprogs \
    git \
    iproute2 \
    openssl \
    qemu-system-x86_64 \
    shadow \
    slirp4netns \
    sqlite-libs \
    tini \
    util-linux


COPY --from=builder /out/spindle /usr/local/bin/spindle
COPY --from=builder /out/spindle-microvm-run /usr/local/bin/spindle-microvm-run
RUN chmod 0755 /usr/local/bin/spindle /usr/local/bin/spindle-microvm-run

COPY <<'EOF' /usr/local/bin/spindle-entrypoint.sh
#!/bin/sh
set -eu

[ -z "${SPINDLE_SERVER_OWNER:-}" ] && [ -r /shared/owner-did ] && \
    export SPINDLE_SERVER_OWNER="$(cat /shared/owner-did)"
: "${SPINDLE_SERVER_OWNER:?set via env or /shared/owner-did}"

# spindle won't make a key, so only dev gets one generated here
if [ "${SPINDLE_SERVER_DEV:-}" = "true" ] && [ -n "${SPINDLE_SERVER_KEY_PATH:-}" ] && [ ! -f "${SPINDLE_SERVER_KEY_PATH}" ]; then
    mkdir -p "$(dirname "${SPINDLE_SERVER_KEY_PATH}")"
    openssl ecparam -name prime256v1 -genkey -noout -out "${SPINDLE_SERVER_KEY_PATH}"
    chmod 600 "${SPINDLE_SERVER_KEY_PATH}"
fi

# executors read their mill token from a file seeded by the mill-tokens
# service (command substitution strips the trailing newline)
[ -z "${SPINDLE_MILL_SHARED_SECRET:-}" ] && [ -n "${SPINDLE_MILL_TOKEN_FILE:-}" ] && [ -r "${SPINDLE_MILL_TOKEN_FILE}" ] && \
    export SPINDLE_MILL_SHARED_SECRET="$(cat "${SPINDLE_MILL_TOKEN_FILE}")"

mkdir -p /var/lib/spindle /var/lib/spindle/overlays /var/log/spindle

if [ -f /usr/local/share/ca-certificates/caddy.crt ]; then
    update-ca-certificates
fi

exec /usr/local/bin/spindle run
EOF
RUN chmod +x /usr/local/bin/spindle-entrypoint.sh

VOLUME /var/lib/spindle
EXPOSE 6555

ENTRYPOINT ["/sbin/tini", "--"]
CMD ["/usr/local/bin/spindle-entrypoint.sh"]
