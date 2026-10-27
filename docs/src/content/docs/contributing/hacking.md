---
title: Local development
description:
  Run the whole Tangled stack locally with localinfra/pc, and work on
  web, bobbin, knot2 and spindle.
---

`localinfra/pc` runs a local copy of the whole network as plain
processes under [process-compose](https://github.com/F1bonacc1/process-compose):
a PLC directory, two PDSes, a knot, hydrant, bobbin, knotmirror,
deliberi, spindle and the web app, all behind Caddy on fake public
hostnames under `*.tngl.boltless.dev`. Services reach each other over
those hostnames with real TLS, the same way they would in production.
Each service is sandboxed so it can only reach loopback.

```sh
nix run .#localinfra
```

`localinfra/pc/README.md` has the full reference.

## Prerequisites

- Nix. Without it, `localinfra/pc/bin/up` works too, but you have to
  install the toolchain yourself; `bin/doctor` lists what's missing.
- Port 443 free on the host, or set `TNGL_HTTPS_PORT` in
  `localinfra/pc/.env`. On Linux, run
  `sudo sysctl -w net.ipv4.ip_unprivileged_port_start=443`.
- On Linux: unprivileged user namespaces and a `/etc/subgid` entry for
  your user.

## Setup

1. Start the stack once. The first run fetches and builds everything,
   and creates the dev CA at `localinfra/certs/root.crt`.

   ```sh
   nix run .#localinfra
   ```

2. Trust the CA. On macOS:

   ```sh
   sudo security add-trusted-cert -d -r trustRoot \
     -k /Library/Keychains/System.keychain ./localinfra/certs/root.crt
   ```

   Some browsers keep their own trust store; import the certificate
   there too.

3. Make `*.tngl.boltless.dev` resolve on the host, since the PDS checks
   handles over DNS. On macOS:

   ```sh
   sudo mkdir -p /etc/resolver
   printf 'nameserver 127.0.0.1\nport 5354\n' | sudo tee /etc/resolver/tngl.boltless.dev
   ```

Useful commands, run from `localinfra/pc`:

```sh
bin/pc process list            # check running services
bin/pc process restart knot2   # restart one service
bin/pc down                    # stop the stack
```

State lives in `.localinfra/` at the repository root. Delete it for a
clean reseed.

## Seeded data

The one-shot `init-data` process seeds the stack on first start:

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

Later runs skip seeding while `.localinfra/data/init-data.stamp`
matches; delete the stamp to reseed. After a failed import, delete
`.localinfra/data/knot2` too, since a rerun skips repos the knot
already has.

Open the web app at <https://web.tngl.boltless.dev> and log in with a
seeded handle such as `alice.pds.tngl.boltless.dev`.

## Services

| Service                                     | URL                                                     | Role                                                            |
| ------------------------------------------- | ------------------------------------------------------- | --------------------------------------------------------------- |
| `plc`                                       | plc.tngl.boltless.dev                                   | PLC directory (Postgres-backed)                                 |
| `pds`                                       | pds.tngl.boltless.dev                                   | Reference PDS for user accounts, with tangled's signup route    |
| `tranquil`, `tranquil-gate`                 | tranquil.tngl.boltless.dev, delegates.tngl.boltless.dev | Second PDS for organization accounts, and its provisioning gate |
| `knot2`                                     | knot2.tngl.boltless.dev (SSH on host port 2223)         | The knot                                                        |
| `hydrant`                                   | hydrant.tngl.boltless.dev                               | Record indexer feeding bobbin, knotmirror, deliberi and spindle |
| `bobbin`                                    | bobbin.tngl.boltless.dev                                | Read API                                                        |
| `knotmirror`                                | mirror.tngl.boltless.dev                                | Git mirror                                                      |
| `pocket`                                    | pocket.tngl.boltless.dev                                | Preferences store                                               |
| `zoekt-webserver`, `zoekt-tngl-indexserver` | zoekt.tngl.boltless.dev                                 | Code search                                                     |
| `deliberi`                                  | deliberi.tngl.boltless.dev                              | Notifications, email, signup                                    |
| `ozone`                                     | ozone.tngl.boltless.dev                                 | Moderation                                                      |
| `migrator`, `github-stub`                   | migrator.tngl.boltless.dev, github.tngl.boltless.dev    | GitHub import against a fake GitHub                             |
| `web`                                       | web.tngl.boltless.dev                                   | SvelteKit frontend (production build)                           |
| `camo`, `avatar`                            | camo.tngl.boltless.dev, avatar.tngl.boltless.dev        | Image proxy and avatar workers under wrangler                   |
| `caddy`, `dns`, `postgres`, `redis`         |                                                         | Plumbing                                                        |

Host ports for each service are in `localinfra/pc/ports.env` and
`localinfra/pc/services/*/ports.env`.

## Profiles

Some services only run under a profile. Pass `--profile <name>` (or set
`TNGL_PROFILES=a,b`):

```sh
nix run .#localinfra -- --profile spindle --profile observability
```

- `spindle`: spindle with the dummy engine, so no KVM.
- `ncps`: ncps, the Nix cache spindle uses.
- `microvm`: Linux only. Spindle with the real microVM engine, implying
  `spindle` and `ncps`. Needs `/dev/kvm`, `/dev/vhost-vsock` and
  `/dev/net/tun` writable.
- `observability`: Prometheus, Loki, Tempo, an OTLP gateway and
  Grafana.
- `pdsls`: PDS browser at pdsls.tngl.boltless.dev; needs bun and a CPU
  with AVX2.
- `sites`: the sites worker with its local R2 bridge, and sitesd.

## Working on components

Services run what is already built, so build and restart to pick up
edits. `localinfra/pc/.env` can swap a service's program
(`FOO_BIN`) or its whole command (`FOO_CMD`); see
`localinfra/pc/README.md`.

**web.** The `web` process serves a production build, rebuilt on the
next start when `web/` changes. For live reloading, after the first
run, swap it for the dev server in `localinfra/pc/.env`:

```sh
WEB_CMD='cd "$TNGL_ROOT/web" && exec "$WEB_BIN" dev --host 127.0.0.1 --port "$TNGL_WEB_PORT" --strictPort'
```

Checks: `pnpm lint`, `pnpm check`, `pnpm test`.

**bobbin, knot2, knotmirror.** Built with cargo into `target/`.
Rebuild and restart, for example
`cargo build -p knot-server && bin/pc process restart knot2`. On macOS
cargo needs `nix develop`, because `.cargo/config.toml` names a Nix
linker. Inside `knot2/`, `just checks` runs the lints CI runs.

**spindle.** Built with `nix build .#spindle` on start. Go tests:
`go test ./spindle/...`.

## Regenerating lexicon code

After editing `lexicons/`:

- Go bindings (`api/tangled`, `api/org_tangled`): `nix run .#lexgen`.
- Web types (`web/src/lib/api/lexicons`): `pnpm codegen` in `web/`.
- Rust types in `crates/lexicons` are generated by its build script on
  the next `cargo build`.

[Contribution Guide](/docs/contributing/guide/) covers commit style and
sign-off.
