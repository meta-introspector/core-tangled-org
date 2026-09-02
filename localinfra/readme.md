Heavily inspired by [frontpage dev environment](https://github.com/frontpagefyi/frontpage/blob/10678df9c3f72cbd82f0856a9f99c74dd22326d8/apps/frontpage/local-infra/README.md).

Tangled's setup is slightly more involved because services inside the network need to reach the PDS over its **public** hostname with **valid TLS** — federation paths (DID resolution, OAuth, etc.) round-trip through the same URLs an external client would use.

For example, resolving `alice.pds.tngl.boltless.dev` yields an `#atproto_pds` service pointing at `https://pds.tngl.boltless.dev`. Knot and spindle running inside docker must hit that exact URL and trust its cert.

To make that work:

- Caddy's dev root CA is mounted into every container that talks to another service over HTTPS.
- The Docker network uses an unrouted "public" subnet so the SSRF dialer doesn't reject container IPs as private.

## What's inside:

- [did-method-plc](https://github.com/did-method-plc/did-method-plc) (<https://plc.tngl.boltless.dev>)
- atproto_pds (<https://pds.tngl.boltless.dev>)
- jetstream (<https://jetstream.tngl.boltless.dev>)
- knot (<https://knot2.tngl.boltless.dev>)
- spindle (<https://spindle.tngl.boltless.dev>)
- knotmirror (<https://mirror.tngl.boltless.dev>)
- appview (<https://tngl.boltless.dev>) (live reloading)
- [ncps](https://github.com/kalbasit/ncps) nix binary cache (internal, `http://ncps:8501`)
- pdsls (<https://pdsls.tngl.boltless.dev>)
- bobbin (<https://bobbin.tngl.boltless.dev>, host `:8090`)
- hydrant indexer + record/identity resolver feeding bobbin (internal)
- camo (<https://camo.tngl.boltless.dev>) and avatar
  (<https://avatar.tngl.boltless.dev>), the workers from `camo/` and `avatar/`
  under wrangler. avatar resolves against the local plc, so it serves real
  avatars for accounts that have one and a generated placeholder otherwise
- web/ sveltekit frontend (host `127.0.0.1:5174`, live reloading)
- caddy reverse proxy

## Setup

1. Generate the dev CA from the repo root:
    ```bash
    mkdir -p localinfra/certs &&
    openssl req -x509 -newkey rsa:2048 \
        -keyout localinfra/certs/root.key \
        -out localinfra/certs/root.crt \
        -days 3650 -nodes \
        -subj "/CN=Tangled Dev CA" \
        -addext "basicConstraints=critical,CA:TRUE,pathlen:1" \
        -addext "keyUsage=critical,keyCertSign,cRLSign" \
        -addext "nameConstraints=critical,permitted;DNS:tngl.boltless.dev"

    test -f localinfra/certs/service-auth.env || (
        umask 077
        nix develop .#default -c go run ./cmd/knotmirror generate-service-auth-key \
            > localinfra/certs/service-auth.env
    )
    ```
2. Trust generated `localinfra/certs/root.crt` in your system's trust store.
  - For example in MacOS, run
    ```bash
    sudo security add-trusted-cert -d -r trustRoot \
      -k /Library/Keychains/System.keychain \
      ./localinfra/certs/root.crt
    ```
  - Depending on your browser you may have to import the certificate into your browser profiles too as some have their own certs do not use your system ones
3. Fetch the appview's vendored static assets. The tailwind service writes
   `tw.css` alone, so skipping this leaves the appview without htmx, mermaid,
   mathjax, fonts or icons:
    ```bash
    ./localinfra/scripts/appview-static-files.sh
    ```
4. For the `linux` profile's spindle, prepare its microVM images, written under
   `out/localinfra-spindle-images`:
    ```bash
    ./localinfra/scripts/prepare-spindle-images.sh
    ```

   spindle's nix builds pull store paths through `ncps`, which proxies
   `cache.nixos.org`. They also fetch `github:` flakerefs straight from
   `github.com` as a tarball, so `ncps` never sees those. Both services join a
   second bridge, `upstream-cache`, and so does knot2. `repo.create` for `core`
   passes `https://knot1.tangled.sh/...` as its `source`, and the clone runs
   inside knot2. The seed only posts the URL, so knot2 is the container that
   needs the route out. Everything else stays on `tngl` alone, which is
   `internal: true` and answers NXDOMAIN for any name outside the project.
   Without that bridge the profile fails on the first flake input or store
   path it tries to fetch.

5. `podman compose build` (or `docker compose build`), then warm the dev-loop
   cache volumes while you still have a route out. air rebuilds the appview,
   cargo rebuilds bobbin, and pnpm installs web/camo/avatar, all into volumes
   that a container can't fill from inside `internal: true`:
    ```bash
    ./localinfra/scripts/warm-caches.sh
    ```
   The script calls `podman run` with the volume and image names podman-compose
   uses, so on docker you run its five commands by hand. Run it again after a
   `Cargo.lock` or `pnpm-lock.yaml` change. Otherwise the container-start
   `cargo build` and `pnpm install` try crates.io and the npm registry from
   inside `tngl`, where a stale cache reads as a network error.
6. `podman compose up` (or `docker compose up`)
7. AppView will be running on `127.0.0.1:3000` with four test users: `alice`, `bob`, `charlie`, and `david`, all under `pds.tngl.boltless.dev` and using the password `password`. Deliberi also bootstraps a verified `${user}@pds.tngl.boltless.dev` address for each account. Use that address as `user.email` when making local Git commits that should appear in profile activity.

   On rootless podman, caddy's published `80:80`/`443:443` need
   `net.ipv4.ip_unprivileged_port_start` at or below 80 (`sudo sysctl -w
   net.ipv4.ip_unprivileged_port_start=80`, persisted in the host config).

   Rootless podman with `internal: true` has one more trap: netavark doesn't
   write firewall rules for an internal network, and that includes the accept
   rule for aardvark-dns on the bridge gateway. Where the host input policy
   drops, containers lose name resolution rather than egress, and `postgres`
   and `redis` failing to resolve reads as a broken DNS setup. See
   [netavark#1055](https://github.com/containers/netavark/issues/1055) and
   [podman#26917](https://github.com/containers/podman/issues/26917). Docker
   answers on 127.0.0.11 without a gateway hop and is unaffected.

   Signup is the one flow `internal: true` shuts off: the appview and deliberi
   both verify a Turnstile token against `challenges.cloudflare.com` from
   `tngl`. With the secret key unset, which is how the dev stack runs, each
   bails out before the call, so signup answers a captcha error. Set
   `TANGLED_CLOUDFLARE_TURNSTILE_SECRET_KEY` or
   `DELIBERI_TURNSTILE_SECRET_KEY` and it answers 500 until you put both
   services on `upstream-cache` too.

`TANGLED_APPVIEW_HOST` must be a loopback IP with the mapped port (`127.0.0.1:3000`), not `localhost`: atproto's dev OAuth client requires a loopback IP for the redirect URI. If you remap the published appview port, update `TANGLED_APPVIEW_HOST` in `docker-compose.yml` to match.

## Observability

Prometheus, Grafana, Tempo, and Loki are available through the optional `observability` profile. To run the standalone spindle with metrics, traces, and remote logs:

```bash
SPINDLE_TRACING_ENDPOINT=tempo:4318 \
SPINDLE_TRACING_INSECURE=true \
SPINDLE_LOGGING_ENDPOINT=loki:3100 \
SPINDLE_LOGGING_INSECURE=true \
docker compose --profile linux --profile observability up
```

The endpoint values above are addresses on the Compose network. Leaving either endpoint empty disables that OTLP exporter; Prometheus metrics and JSON logs on stderr remain enabled.

The profile exposes:

- Grafana at <http://127.0.0.1:3001>, with the `Spindle Overview` dashboard and Prometheus, Tempo, and Loki datasources provisioned
- Prometheus at <http://127.0.0.1:9090>; use `/targets` to verify the internal `spindle:9091/metrics` scrape
- Tempo at <http://127.0.0.1:3200>
- Loki at <http://127.0.0.1:3100>

For mill mode, include both Compose files:

```bash
SPINDLE_TRACING_ENDPOINT=tempo:4318 \
SPINDLE_TRACING_INSECURE=true \
SPINDLE_LOGGING_ENDPOINT=loki:3100 \
SPINDLE_LOGGING_INSECURE=true \
docker compose -f docker-compose.yml -f docker-compose.mill.yml --profile linux --profile observability up
```

The mill Prometheus configuration scrapes the mill host and all three executors. Grafana links metric exemplars to Tempo traces and trace IDs in Loki logs back to Tempo.

## bobbin stack

The `web` service runs `vite dev` against the local bobbin on
`http://127.0.0.1:5174` (port 5174 so it doesn't clash with a host-side
`pnpm dev` on 5173). For host-side `web/` dev, point the frontend at the
local bobbin (e.g. in `web/.env`):

```bash
BOBBIN_URL=http://127.0.0.1:8090
# leave unset to read repositories directly from their knots
KNOTMIRROR_URL=https://mirror.tngl.boltless.dev
VITE_HANDLE_RESOLVER_URL=https://pds.tngl.boltless.dev
VITE_PLC_DIRECTORY_URL=https://plc.tngl.boltless.dev
```

## Mill mode

The default stack runs one standalone spindle. `docker-compose.mill.yml` is an overlay that splits that into the distributed arch: the primary spindle becomes the mill host (`role=mill`, it only places jobs) and a three-executor fleet (`role=executor`) runs the engines.

```bash
docker compose -f docker-compose.yml -f docker-compose.mill.yml --profile linux up
```

The executors differ on the two axes placement cares about, so you can watch candidates get filtered and ranked:

| executor   | labels        | images      | runs                        |
|------------|---------------|-------------|-----------------------------|
| executor-a | `linux, fast` | full        | `image/alpine, image/nixos` |
| executor-b | `linux, slow` | full        | `image/alpine, image/nixos` |
| executor-c | `linux, gpu`  | alpine only | `image/alpine`              |

So `image: nixos` has two candidates, `image: alpine` has three, and `runs_on: [gpu]` pins to executor-c. The alpine-only image set is staged by `prepare-spindle-images.sh` (step 5) alongside the full one, no extra step.

Each executor needs its own identity (one live session per token), so the `mill-tokens` service registers a token per executor in the mill db and drops it into the shared volume for the executor to read.
