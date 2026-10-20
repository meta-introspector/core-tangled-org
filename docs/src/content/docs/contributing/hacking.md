---
title: Local development
description:
  Run the whole Tangled stack locally with the localinfra compose setup,
  and work on web, bobbin, knot2 and spindle.
---

The repository ships a local copy of the whole network in
`docker-compose.yml`: a PLC directory, two PDSes, a knot, hydrant,
bobbin, gitmirror, deliberi, spindle and the web app, all behind Caddy
on fake public hostnames under `*.tngl.boltless.dev`. Services reach
each other over those hostnames with real TLS, the same way they would
in production.

```sh
./localinfra/scripts/make-certs.sh
podman compose up
```

## Prerequisites

- Podman with `podman compose` (the cache-warming script calls
  `podman run` directly; the rest also works with Docker Compose).
- Nix, to build the spindle microVM images.
- Linux with `/dev/kvm`, `/dev/vsock` and `/dev/net/tun` for the spindle
  and ncps services. They sit in the `linux` compose profile; without it
  the stack runs with no CI.
- Ports 80 and 443 free on the host. On rootless Podman run
  `sudo sysctl -w net.ipv4.ip_unprivileged_port_start=80`.

## Setup

1. Generate the dev CA and local secrets. This writes
   `localinfra/certs/root.crt` plus `github.env`, `migrator.env` and
   `service-auth.env`, and skips files that already exist.

   ```sh
   ./localinfra/scripts/make-certs.sh
   ```

2. Trust the CA. On macOS:

   ```sh
   sudo security add-trusted-cert -d -r trustRoot \
     -k /Library/Keychains/System.keychain ./localinfra/certs/root.crt
   ```

   Some browsers keep their own trust store; import the certificate
   there too.

3. Build the spindle images into `out/localinfra-spindle-images`:

   ```sh
   ./localinfra/scripts/prepare-spindle-images.sh
   ```

4. Build the images and warm the cargo and pnpm cache volumes. The
   internal network can't reach crates.io or npm, so containers can't
   fetch dependencies themselves. Rerun the warm-up after changing
   `Cargo.lock` or `pnpm-lock.yaml`.

   ```sh
   podman compose build
   ./localinfra/scripts/warm-caches.sh
   ```

5. Start the stack:

   ```sh
   podman compose --profile linux up
   ```

If your host firewall drops input by default, trust the `11.0.0.0/24`
subnet (for example
`firewall-cmd --zone=trusted --add-source=11.0.0.0/24`), or `postgres`
won't resolve.

`./localinfra/scripts/infra-clear.sh` stops the stack and deletes its
volumes except the build caches, for a clean reseed.

## Seeded data

The one-shot `init-data` service seeds the stack on first start:

- Accounts `alice`, `bob`, `charlie` and `david` on
  `pds.tngl.boltless.dev`, password `password`. Deliberi gives each a
  verified `<user>@pds.tngl.boltless.dev` email; use it as `user.email`
  for commits that should show in profile activity.
- Account `troy` on the tranquil PDS, for organization and delegation
  testing.
- Repositories on knot2: `core` (imported from tangled.org),
  `empty-repo`, `core-fork`, and organization copies `org-core`,
  `org-core-fork`, `org-empty-repo`, plus label definitions and sample
  records.

alice is the knot2 admin.

Open the web app at <https://web.tngl.boltless.dev> (or
`http://127.0.0.1:5174`) and log in with a seeded handle such as
`alice.pds.tngl.boltless.dev`.

:::note

Signup doesn't work locally: deliberi checks the Turnstile captcha
against Cloudflare, which the internal network can't reach.

:::

## Services

| Service                                     | URL                                                     | Role                                                            |
| ------------------------------------------- | ------------------------------------------------------- | --------------------------------------------------------------- |
| `plc`                                       | plc.tngl.boltless.dev                                   | PLC directory (Postgres-backed)                                 |
| `pds`                                       | pds.tngl.boltless.dev                                   | Reference PDS for user accounts                                 |
| `tranquil`, `tranquil-gate`                 | tranquil.tngl.boltless.dev, delegates.tngl.boltless.dev | Second PDS for organization accounts, and its provisioning gate |
| `knot2`                                     | knot2.tngl.boltless.dev (SSH on host port 2223)         | The knot                                                        |
| `hydrant`                                   | internal `:3000`                                        | Record indexer feeding bobbin, gitmirror, deliberi and spindle  |
| `bobbin`                                    | bobbin.tngl.boltless.dev, host `:8090`                  | Read API                                                        |
| `gitmirror`                                 | mirror.tngl.boltless.dev                                | Git mirror                                                      |
| `pocket`                                    | pocket.tngl.boltless.dev, host `:3100`                  | Preferences store                                               |
| `zoekt-webserver`, `zoekt-tngl-indexserver` | zoekt.tngl.boltless.dev                                 | Code search                                                     |
| `deliberi`                                  | deliberi.tngl.boltless.dev, host `:6565`                | Notifications, email, signup                                    |
| `migrator`, `github-stub`                   | migrator.tngl.boltless.dev, github.tngl.boltless.dev    | GitHub import against a fake GitHub                             |
| `spindle`, `ncps`                           | spindle.tngl.boltless.dev                               | CI runner and its Nix cache (`linux` profile)                   |
| `web`                                       | web.tngl.boltless.dev, host `:5174`                     | SvelteKit frontend, live reloading                              |
| `camo`, `avatar`                            | camo.tngl.boltless.dev, avatar.tngl.boltless.dev        | Image proxy and avatar workers under wrangler                   |
| `pdsls`                                     | pdsls.tngl.boltless.dev, host `:8081`                   | PDS browser for inspecting records                              |
| `caddy`, `dns`, `postgres`, `redis`         |                                                         | Plumbing                                                        |

## Overlays

**Mill mode.** `docker-compose.mill.yml` turns the spindle into a mill
and adds three executors with different labels and images, so you can
watch job placement:

```sh
podman compose -f docker-compose.yml -f docker-compose.mill.yml --profile linux up
```

**Observability.** The `observability` profile adds Prometheus
(`127.0.0.1:9090`), Grafana (`127.0.0.1:3001`), Tempo and Loki. Point
services at them:

```sh
SPINDLE_TRACING_ENDPOINT=tempo:4318 SPINDLE_TRACING_INSECURE=true \
SPINDLE_LOGGING_ENDPOINT=loki:3100 SPINDLE_LOGGING_INSECURE=true \
BOBBIN_OTLP_ENDPOINT=http://otlp-gateway:4318 \
podman compose --profile linux --profile observability up
```

## Working on components

**web.** The `web` container runs `vite dev` on the bind-mounted `web/`
and reloads on save. To run it on the host instead, set in `web/.env`:

```sh
BOBBIN_URL=http://127.0.0.1:8090
VITE_HANDLE_RESOLVER_URL=https://tranquil.tngl.boltless.dev,https://pds.tngl.boltless.dev
VITE_PLC_DIRECTORY_URL=https://plc.tngl.boltless.dev
```

then `pnpm install && pnpm dev` in `web/`. Checks: `pnpm lint`,
`pnpm check`, `pnpm test`.

**bobbin.** The container builds bobbin from the mounted source when it
starts. Restart it to pick up changes: `podman compose restart bobbin`.
Tests: `cargo test -p bobbin-xrpc` and friends.

**knot2.** The knot is built into its image. Rebuild and restart:
`podman compose up -d --build knot2`. Inside `knot2/`, `just checks`
runs the lints CI runs.

**spindle.** Also built into its image:
`podman compose up -d --build spindle`. Go tests:
`go test ./spindle/...`.

## Regenerating lexicon code

After editing `lexicons/`:

- Go bindings (`api/tangled`, `api/org_tangled`): `nix run .#lexgen`.
- Web types (`web/src/lib/api/lexicons`): `pnpm codegen` in `web/`.
- Rust types in `crates/lexicons` are generated by its build script on
  the next `cargo build`.

[Contribution Guide](/contributing/guide/) covers commit style and
sign-off.
