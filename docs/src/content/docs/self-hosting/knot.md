---
title: Run a knot
description:
  Install and run knot 2, the server that hosts your git repositories
  and their repo accounts.
---

A knot is the server that stores your git repositories, serves them over
SSH and HTTPS, and acts as the PDS for each repository's DID. The
current implementation is knot 2, a single Rust binary called
`knot-server` with no database: git is the only store, plus a sealed key
file.

If you already run the Go knot (`knotserver`), follow
[Upgrading to Knot 2](/docs/upgrading/knot-2/) instead. It reuses
your hostname, repositories, and keys.

A minimal config for a knot behind a reverse proxy on the same host:

```toml
[server]
hostname = "knot.example.com"
admins = ["did:plc:yourdid"]
listen_addr = "127.0.0.1:5555"
ssh_host_key_file = "/var/lib/knot/ssh_host_key"

[repo]
scan_path = "/var/lib/knot/repos"

[secrets]
sealed_key_file = "/var/lib/knot/sealed-keys"
master_key_env = "KNOT_MASTER_KEY"

[atproto]
plc_directory = "https://plc.directory"

[xrpc]
trusted_proxy_header = "x-forwarded-for"
trusted_proxies = ["127.0.0.1", "::1"]
```

## Requirements

- A Linux machine that stays online. Under a container memory limit the
  knot sizes its thread pool and memory from the cgroup, so
  `resources.*` can stay at `0` (automatic).
- A DNS name pointing at it. The name becomes the knot's identity,
  `did:web:<hostname>`, and every repo DID the knot mints names
  `https://<hostname>` as its PDS. Changing it later breaks those links,
  so choose one you'll keep.
- Your own DID, which becomes the first admin. Resolve your handle at
  [pds.ls](https://pds.ls) if you don't know it.
- TLS: either a reverse proxy (Caddy, nginx) or the knot's built-in TLS
  with ACME.

## Master key and sealed keys

The knot signs its own records and every repo DID's PLC operations with
keys kept in a sealed file (`secrets.sealed_key_file`). The file is
encrypted with a 32-byte master key that the knot reads from the
environment variable named by `secrets.master_key_env`. The knot creates
the sealed file, and the SSH host key, on first start.

```sh
printf 'KNOT_MASTER_KEY=%s\n' "$(openssl rand -base64 32)" | sudo tee /etc/knot/knot.env > /dev/null
sudo chmod 600 /etc/knot/knot.env
```

:::caution

Back up the master key somewhere other than the knot. The sealed file is
useless without it, and the key is useless without the file. If you lose
either, the repositories stay readable as plain git, but the knot can no
longer sign for its repo DIDs, so it loses control of every repository's
identity.

:::

## SSH port

The knot runs its own SSH server; it doesn't use `sshd`,
`AuthorizedKeysCommand`, or a `git` shell account. It listens on
`[::]:2222` by default. Tangled builds SSH clone URLs without a port, so
on 2222 every user has to write `ssh://knot.example.com:2222/...` or add
a `~/.ssh/config` block:

```
Host knot.example.com
    Port 2222
```

To give the knot port 22, move the system `sshd` first, or bind the knot
to a second IP address with `ssh_listen_addr = "<second-ip>:22"`. Moving
`sshd` can lock you out of the machine. Keep a second SSH session open,
add the new port alongside 22 (in `sshd_config`, or in `ssh.socket` if
`systemctl is-enabled ssh.socket` says `enabled`), open it in the
firewall, and confirm a login on the new port from another terminal
before removing 22. The
[knot 2 README](https://tangled.org/did:plc:j5hmlfdrwkvtxm7cjmu7j2is/blob/master/knot2/README.md)
walks through each step.

## Configuration

Generate a template with every key, its default, and its environment
variable, then fill in the required values:

```sh
knot-server config-template > config.toml
```

| Key                        | Required | Meaning                                                                |
| -------------------------- | -------- | ---------------------------------------------------------------------- |
| `server.hostname`          | yes      | Public hostname and `did:web` identity                                 |
| `server.admins`            | yes      | Admin DIDs. The first is the knot owner                                |
| `server.ssh_host_key_file` | yes      | Where the SSH host key lives (created if missing, must be mode 600)    |
| `repo.scan_path`           | yes      | Repository directory. Must already exist and be writable               |
| `secrets.sealed_key_file`  | yes      | Sealed key store (created if missing)                                  |
| `secrets.master_key_env`   | yes      | Name of the env var holding the master key                             |
| `atproto.plc_directory`    | yes      | PLC directory, normally `https://plc.directory`. No default on purpose |
| `git.object_format`        | no       | `sha256` (default) or `sha1`, for new repositories only                |
| `acl.admission`            | no       | `closed` (default) or `open`                                           |
| `lfs.store_path`           | no       | Turns on Git LFS. Must already exist and be writable                   |

Every key outside `[messages]` can also come from a `KNOT_*` environment
variable, and the variable wins over the file. The binary reads
`--config <file>`, then `KNOT_CONFIG`, then `/etc/knot/config.toml`.
Check a config before starting:

```sh
$ knot-server --config config.toml validate
configuration is valid
```

`validate` also checks the paths, permissions, and master key.
`validate --config-only` skips those checks.
[Knot Configuration](/docs/reference/knot-config/) lists every key.

:::note

New repositories are SHA-256 by default. A SHA-256 repository can't push
to or fetch from a SHA-1 one, so if your users will mirror from SHA-1
hosts such as GitHub, set `git.object_format = "sha1"` before anyone
creates a repository. The setting never changes existing repositories.

:::

## Install on NixOS

Import `nixosModules.knot-rs` from the flake. The module renders
`/etc/knot/config.toml` from `settings`, runs
`knot-server validate --config-only` on it at build time, creates the
state directory, and runs a hardened `knot-rs` service as the `knot`
user.

```nix
{
  inputs.tangled.url = "git+https://tangled.org/did:plc:j5hmlfdrwkvtxm7cjmu7j2is";
  outputs = { nixpkgs, tangled, ... }: {
    nixosConfigurations.knot = nixpkgs.lib.nixosSystem {
      system = "x86_64-linux";
      modules = [ tangled.nixosModules.knot-rs ./knot.nix ];
    };
  };
}
```

```nix
# knot.nix
{
  services.tangled.knot-rs = {
    enable = true;
    environmentFile = "/etc/knot/knot.env";   # holds KNOT_MASTER_KEY
    settings = {
      server = {
        hostname = "knot.example.com";
        admins = [ "did:plc:yourdid" ];
      };
      atproto.plc_directory = "https://plc.directory";
      xrpc = {
        trusted_proxy_header = "x-forwarded-for";
        trusted_proxies = [ "127.0.0.1" "::1" ];
      };
    };
  };
}
```

Module defaults differ from the binary's: `listen_addr` is
`127.0.0.1:5555` (for a proxy on the same host), and the repos, sealed
keys (`sealed-keys`), and host key (`ssh_host_key`) live under
`stateDir` (`/var/lib/knot`). The build fails without `environmentFile`,
and it fails if `ssh_listen_addr` uses a port that `services.openssh`
also listens on. `openFirewall` (default `true`) opens every
non-loopback listen port, plus the UDP port for HTTP/3 when the knot
terminates TLS.

## Install with systemd

Build the binary with `nix build .#knot-rs` (or
`cargo build --release -p knot-server`) and install it to
`/usr/local/bin/knot-server`. Then install
[`systemd/knot.service`](https://tangled.org/did:plc:j5hmlfdrwkvtxm7cjmu7j2is/blob/master/systemd/knot.service)
to `/etc/systemd/system/`:

```sh
sudo useradd --system --home-dir /var/lib/knot git
sudo install -d -o git -g git -m 750 /var/lib/knot /var/lib/knot/repos
sudo install -o git -g git -m 640 config.toml /var/lib/knot/config.toml
sudo systemctl enable --now knot
```

The unit runs as `git`, reads `/var/lib/knot/config.toml` and
`/etc/knot/knot.env`, and uses `ProtectSystem=strict` with
`ReadWritePaths=/var/lib/knot`. Anything the knot writes elsewhere (an
LFS store or ACME cache on another disk) needs its own `ReadWritePaths=`
line, and `ProtectHome=true` must go if any path is under `/home`. The
two `CAP_NET_BIND_SERVICE` lines are only needed for ports below 1024.

## Install with a container

Build the distroless image from the repository root, or pull the
published Debian-based image:

```sh
podman build -f knot2/Containerfile -t localhost/knot:2 .
podman pull atcr.io/tangled.org/knot:2
```

The two images differ. The local build has its binaries in
`/usr/local/bin` and runs as root. The published image has them in
`/usr/bin`, runs as uid 1000, and bakes in `KNOT_SCAN_PATH`,
`KNOT_SEALED_KEY_FILE`, `KNOT_SSH_HOST_KEY_FILE`, and
`KNOT_MASTER_KEY_ENV`, which override your config file. Set those
variables to your mounted paths, or the knot generates a new identity on
a path nothing persists. `atcr.io/tangled.org/knot:latest` is still the
Go knot; ask for `:2`.

```yaml
services:
  knot:
    image: atcr.io/tangled.org/knot:2
    restart: unless-stopped
    env_file: ./knot.env
    command: ["--config", "/etc/knot/config.toml"]
    environment:
      KNOT_SCAN_PATH: /data/repos
      KNOT_SEALED_KEY_FILE: /data/secrets/sealed-keys
      KNOT_SSH_HOST_KEY_FILE: /data/ssh/host_key
      KNOT_MASTER_KEY_ENV: KNOT_MASTER_KEY
    ports:
      - "22:2222"
      - "127.0.0.1:5555:5555"
    volumes:
      - ./config.toml:/etc/knot/config.toml:ro
      - ./repos:/data/repos
      - ./secrets:/data/secrets
      - ./ssh:/data/ssh
```

Create `repos`, `secrets`, and `ssh` before the first start and
`chown -R 1000:1000` them for the published image. Inside the container
keep `listen_addr = "[::]:5555"` so the published port reaches it, and
set `xrpc.trusted_proxies` to the proxy's address as the container sees
it.

## TLS

**Behind a reverse proxy.** Proxy `https://knot.example.com` to port
5555 and tell the knot which header carries the client address. Without
it every client shares the proxy's rate-limit bucket.

```
knot.example.com {
    reverse_proxy 127.0.0.1:5555
}
```

```toml
[xrpc]
trusted_proxy_header = "x-forwarded-for"
trusted_proxies = ["127.0.0.1", "::1"]
```

The knot answers CORS preflight itself, so don't add CORS headers at the
proxy; browsers reject a response with two `Access-Control-Allow-Origin`
values. See [Network and Security](/docs/self-hosting/network/) for how the
forwarded chain is read.

**Terminating TLS in the knot.** This is the only way to get HTTP/3,
since a TCP proxy can't forward QUIC. Use your own certificate
(`tls.cert_path`, `tls.key_path`) or ACME:

```toml
[server]
listen_addr = "[::]:443"

[tls]
acme_enabled = true
acme_cache_dir = "/var/lib/knot/acme"
acme_contact = "you@example.com"
acme_staging = true   # remove once issuance works
```

ACME uses the TLS-ALPN-01 challenge, so the knot itself must answer on
TCP 443 for the hostname. Leave `trusted_proxy_header` unset in this
mode and open 443/udp for HTTP/3 (`tls.http3` defaults to `true`).

## First run

Start the knot and watch the log for `index ready`, then `listening on`.
Right after a start, some requests can briefly answer "still warming,
retry shortly". Then check it from outside:

```sh
$ curl -s https://knot.example.com/xrpc/_health
{"version":"knot 2.0.0"}
$ curl -s https://knot.example.com/xrpc/org.tangled.knot.describeKnot
{"did":"did:web:knot.example.com","version":"v1.15.0","capabilities":[…]}
$ curl -s https://knot.example.com/.well-known/did.json
```

`_health` returns 503 if LFS is enabled and the store isn't writable.
`did.json` is the knot's `did:web` document. Then add the hostname in
Settings → Knots in the web app you use so it's offered when you create
a repository, create one, and push to it.

## Members and invites

Admission is closed by default: knot admins can create repositories, and
everyone else needs to be a member first. Repository owners add their
own collaborators without admin involvement. Set
`acl.admission = "open"` to let anyone create repositories; the ban list
still applies.

The `knot-server admin` commands manage membership from the shell. They
call the running knot at `https://<hostname>` with a shared secret, so
set one up first:

```toml
[acl]
legacy_admin_secret_env = "KNOT_ADMIN_SECRET"
```

Add `KNOT_ADMIN_SECRET=<long random string>` to `knot.env` and restart.
Then, with the same config and environment:

```sh
knot-server --config config.toml admin member add did:plc:friend
knot-server --config config.toml admin member remove did:plc:friend
knot-server --config config.toml admin user ban did:plc:spammer
knot-server --config config.toml admin create-invite-code
```

`create-invite-code` prints JSON with `code`, `url`, and `expiresAt`.
Codes are single-use, expire after two days, and live in memory, so a
restart discards unredeemed codes. A user redeems one by signing in in
the web app and opening its `/invite?knot=knot.example.com&code=<code>`
page (for example `https://tangled.org/invite?knot=…`), which makes them
a member and saves the knot to their settings.

:::note

These admin routes are temporary (`org.tangled.temp.server.*`) and
served on the public HTTP listener behind HTTP Basic auth. Without
`legacy_admin_secret_env`, or with the variable empty, the knot doesn't
serve them at all.

:::

## Git LFS

LFS is off until you set `lfs.store_path`, which turns it on for both
SSH and HTTPS. The directory must exist and be writable, and can sit on
a different disk from the repositories. The knot refuses uploads once
free space drops below `lfs.free_space_floor_bytes` (default 1 GiB) and
rejects objects over `lfs.max_object_bytes` (default 5 GiB). Every
`lfs.gc_interval_secs` (six hours) it deletes objects no ref points at
once they are older than `lfs.gc_grace_secs` (two weeks).

## CI logs over SSH

When a push schedules a pipeline, the knot prints what the spindle
answered to its notification, for example
`ssh -t -p <port> <host> <repo DID> <commit>` from a spindle with
`SPINDLE_SERVER_LOGS_ADDR` set. The knot waits at most two seconds for
that answer. The `cilogs` service answers that address
(`nix build .#cilogs`, or `nixosModules.cilogs`).
It keeps no state besides its host key: per connection it reads the
repository's manifest from its knot, takes the spindle from the
manifest's `did:web`, and follows the run over that spindle's
`org.tangled.ci` XRPC.

| Env var                | Default                 | Description                                                         |
| ---------------------- | ----------------------- | ------------------------------------------------------------------- |
| `CILOGS_LISTEN_ADDR`   | `0.0.0.0:3333`          | SSH listen address                                                  |
| `CILOGS_HOST_KEY_PATH` | unset                   | Host key, created when missing. Unset means `./id_ed25519`          |
| `CILOGS_PLC_URL`       | `https://plc.directory` | Resolves repository DIDs                                            |
| `CILOGS_DEV`           | unset                   | `true` allows HTTP knots and private addresses                      |

The module keeps the host key in `/var/lib/cilogs` and doesn't open the
firewall.

## Updates

Stop, replace the binary or image, start. The knot drains on `SIGTERM`,
giving in-flight clones and pushes up to 40 seconds. It runs git
maintenance (commit-graphs, multi-pack indexes, bitmaps, geometric
repacks) every six hours on its own; set `maintenance.enabled = false`
to do it yourself. Read [Upgrading knots and spindles](/docs/upgrading/knots-and-spindles/) before
each upgrade.

## Troubleshooting

**The knot won't start.** Run `knot-server validate` with the same
config and environment. Common causes: `repo.scan_path` or
`lfs.store_path` doesn't exist or isn't writable, the master key
variable is unset, or the SSH host key is group- or world-readable.

**Push rejected with "this ssh key doesn't match any key published".**
The knot reads SSH keys from each user's PDS (`org.tangled.key.sshKey`
records with the `auth` usage) and caches them for an hour
(`keyfill.ttl_secs`). Check that the key is still published. If the
user's agent offers several keys, they should add `IdentitiesOnly yes`
and an `IdentityFile` for the registered key in `~/.ssh/config`.

**Every user is rate-limited together.** The knot is behind a proxy
without `xrpc.trusted_proxy_header` and `xrpc.trusted_proxies`.

**Clone by DID fails with `.git`.** A trailing `.git` works on
`owner/name` paths but not on the DID form: use
`knot.example.com:did:plc:abc`, not `did:plc:abc.git`.

**The knot can't reach a PDS or PLC on a private network.** Outbound
requests to private, loopback, and link-local addresses are always
refused. Use publicly routable addresses. `KNOT_EXTRA_CA_FILE` adds a CA
bundle for private TLS.

[Knot Configuration](/docs/reference/knot-config/) lists every setting, and
[Backups and Recovery](/docs/self-hosting/backups/) lists what to back up.
