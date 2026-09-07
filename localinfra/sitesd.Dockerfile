# The sitesd dependency tree includes tangled.org/core/orm, which binds
# mattn/go-sqlite3 through cgo, so build with gcc (glibc) and run on glibc.
FROM golang:1.26 AS build

WORKDIR /src
COPY go.mod go.sum ./
RUN go mod download
COPY . .
RUN go build -o /out/sitesd ./cmd/sitesd

FROM debian:bookworm-slim AS runtime
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/*
# local dev: trust the Caddy dev CA so wss://*.tngl.boltless.dev knot feeds and
# any https upstream resolve (production images get their own trust roots)
COPY localinfra/certs/root.crt /usr/local/share/ca-certificates/tngl-dev-ca.crt
RUN update-ca-certificates

COPY --from=build /out/sitesd /usr/local/bin/sitesd
EXPOSE 8080
CMD ["sitesd"]