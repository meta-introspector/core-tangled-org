---
title: Run a spindle
description:
  Run your own spindle CI runner, from a single NixOS host to a mill
  with remote executors.
---

A spindle is Tangled's CI runner: a Go service (`spindle`) that watches
the knots of the repositories it serves, runs their
`.tangled/workflows/*.yml` in microVMs or containers, and serves
pipeline status and logs over XRPC. Its identity is
`did:web:<SPINDLE_SERVER_HOSTNAME>`, and its admins (the owner plus
`SPINDLE_SERVER_ADMINS`) administer it. It serves only them and its
allow-list unless `SPINDLE_SERVER_ADMISSION=open`.

You don't need your own spindle to run CI; the hosted one works with any
knot. Run one when you want CI on your own hardware, or secrets that
never leave it.

The smallest working setup on NixOS:

```nix
{
  imports = [ tangled.nixosModules.spindle ];   # `tangled` is the flake input

  services.tangled.spindle = {
    enable = true;
    server = {
      hostname = "spindle.example.com";
      owner = "did:plc:yourdid";
    };
    keyPath = "/var/lib/secrets/spindle-key.pem";   # see "Signing key" below
    artifactStores.s3.bucket = "";   # keep logs on local disk only
  };

  systemd.tmpfiles.rules = [
    "L+ /var/lib/spindle/images/nixos - - - - ${tangled.packages.x86_64-linux.spindle-nixos-image}"
  ];
}
```

Put the spindle behind an HTTPS reverse proxy that forwards
`https://spindle.example.com` to port 6555, including websocket upgrades
(live logs use them).

## Signing key

A spindle is `did:web:<hostname>`, and other services check what it
signs against the DID document it serves at `/.well-known/did.json`.
That document carries a signing key you provide, so spindle never
generates one: a missing or unreadable file stops startup. Make an EC
P-256 key once, keep it out of the Nix store, and point
`SPINDLE_SERVER_KEY_PATH` (NixOS: `keyPath`) at it:

```sh
openssl ecparam -name prime256v1 -genkey -noout -out /var/lib/secrets/spindle-key.pem
chmod 600 /var/lib/secrets/spindle-key.pem
chown spindle /var/lib/secrets/spindle-key.pem   # whichever user spindle runs as
```

This is a separate file from the OIDC key. Losing it means a new
identity key: services that cached the old document stop trusting the
spindle until they refetch. Executors don't need one.

## Requirements

- **Linux with KVM** for the `microvm` engine: `/dev/kvm`,
  `/dev/vhost-vsock`, `/dev/vsock`, and `/dev/net/tun`, plus
  `qemu-system-<arch>`, `mkfs.ext4` (e2fsprogs), `slirp4netns`, `ip`
  (iproute2), `mount`, and `unshare` (util-linux). Spindle checks the
  tools an image needs right before launching it, so a missing one fails
  that workflow with a clear error. Without KVM, set
  `SPINDLE_MICROVM_PIPELINES_ENABLE_KVM=false` and guests fall back to
  slow software emulation.
- **Docker** (or Podman with Docker compatibility) for the `nixery`
  engine. Each step runs in a container whose image comes from the
  Nixery instance in `SPINDLE_NIXERY_PIPELINES_NIXERY`.
- A recent `git`, checked at startup.
- A public hostname with TLS. Web browsers call the spindle directly for
  pipelines, logs, secrets, and webhooks, so the proxy must send CORS
  headers (spindle doesn't). See
  [Network and Security](/docs/self-hosting/network/).

On NixOS, the module loads the `vhost`, `vsock`, and `vhost_vsock`
kernel modules, enables Docker, and puts `git`, `qemu`, `e2fsprogs`,
`slirp4netns`, `iproute2`, `util-linux`, and `nix` on the service's
`PATH`.

## Install

**NixOS.** Import `nixosModules.spindle` and set
`services.tangled.spindle` as above. State lives in `/var/lib/spindle`
(`spindle.db`, `hydrant/`, `repos/`), logs in `/var/log/spindle`. Secrets
such as AWS credentials go in `environmentFile`, and any `SPINDLE_*`
variable without a module option can go there too (for example the
`SPINDLE_CACHE_*` settings). The module wraps `spindle` on the system
`PATH` with the service's environment, so admin commands like
`spindle quota usage` read the right database.

**Elsewhere.** Build with `nix build .#spindle` or
`go build ./cmd/spindle`, set the environment, and run `spindle` (the
default command is `run`). There is no container image; to run spindle
in a container anyway, pass through
`/dev/kvm`, `/dev/vhost-vsock`, `/dev/vsock`, and `/dev/net/tun`, add
`NET_ADMIN` and `SYS_ADMIN`, and relax seccomp and SELinux/AppArmor
enough for `unshare` and `slirp4netns`. Those privileges make the
container a weak boundary.

:::caution

`SPINDLE_NIXERY_PIPELINES_*` and `SPINDLE_SERVER_DEV` defaults are for a
trusted host. Never set `SPINDLE_SERVER_DEV=true` on a public spindle:
it disables signature verification. Don't set
`SPINDLE_SERVER_DOCKER_SOCKET` unless you trust every workflow, since
the Docker socket gives control of the host.

:::

## MicroVM images

Workflows pick an image by name (`image: nixos`). Spindle looks in
`SPINDLE_MICROVM_PIPELINES_IMAGE_DIR` for a directory `<name>/` holding
`spec.json` next to the kernel, initrd, and store disk, or a flat
`<name>.json` spec. Names match literally and don't depend on the host,
so the same workflow resolves to the same image on every spindle. To
serve several architectures, name images `<name>-<arch>` (such as
`nixos-x86_64` or `alpine-aarch64`) and symlink the short name.

The flake builds the stock images; the `-tarball` variants give a
gzipped tarball to copy to another host:

```sh
nix build .#spindle-nixos-image
nix build .#spindle-alpine-image
nix build .#spindle-almalinux10-image
```

In all three, `nixpkgs` in the guest's flake registry and `NIX_PATH` is
the revision of the flake's locked `nixpkgs` input, and `unstable` is
`https://channels.nixos.org/nixpkgs-unstable/nixexprs.tar.zst`. The NixOS
image carries that nixpkgs in its store; the Alpine and AlmaLinux images
fetch it from `github.com` (about 50 MB) the first time a step uses it.

A custom image must start the `shuttle` guest agent, include an
unprivileged `spindle-workflow` user with a login shell, and provide
`/workspace/repo`. The default image is `nixos-x86_64` for the binary
and `nixos` under the NixOS module.

## Admins, admission and repositories

A spindle doesn't have members, it just agrees to run CI for people.
**Admins** are the owner plus every DID in `SPINDLE_SERVER_ADMINS`
(comma-separated). Admins can edit the allow-list, ban and unban, set
quotas and mint invite codes.

`SPINDLE_SERVER_ADMISSION` decides who else gets CI:

- `closed` (the default) serves only admins and DIDs on the allow-list.
  A fresh spindle serves nobody but its admins until you let people in.
- `open` serves anyone who isn't banned.

A ban always wins, admins included. There's no "empty allow-list means
everyone" any more: if you ran a spindle that relied on that, set
`SPINDLE_SERVER_ADMISSION=open` or allow-list your people before
upgrading, because repositories of everyone else stop being served
(already stored runs stay).

To let someone in on a closed spindle, run one of these on the spindle
host:

```sh
spindle allowlist add friend.example.com   # a handle or a did, also: allowlist remove, list
spindle invite                             # prints a single use code, good for two days
```

Both take effect right away, so the person's next push runs. A running
spindle only backfills what they already had after it restarts, the XRPC
calls below backfill immediately.
Admins can do the same remotely as a service-authenticated XRPC call to
the spindle:

- `org.tangled.temp.spindle.allowList.add` with `{"did": "did:plc:friend"}`
  (and `.remove` / `.list` to manage the list).
- `org.tangled.temp.server.createInviteCode` with `{"useCount": 1}`. It
  answers `{code, expiresAt}`, and the code works once within two
  days. The invitee calls `org.tangled.temp.server.redeemInviteCode` with
  `{"code": "..."}` as themselves, which puts their DID on the allow-list.
  A spent, expired or unknown code is refused with `InviteNotFound`, and a
  banned account can't redeem.

On NixOS, `services.tangled.spindle.allowList` takes a list of DIDs and adds
them every time the spindle starts. It never removes anyone, so entries made
any of the ways above stay.

Spindle learns about records from the Jetstream feed in
`SPINDLE_SERVER_JETSTREAM_ENDPOINT` (default: Bluesky's public
Jetstream) and backfills admins', allow-listed owners' and repo owners'
repositories through an embedded hydrant (`SPINDLE_SERVER_HYDRANT_DIR`),
which fetches those records from their PDS and only runs while it's
catching up.

A repository is served when its record names this spindle, the record
carries a repo DID, its owner is admitted as above, and neither the repo
nor the owner is banned. Pointing a repository at a different spindle
wipes its runs, secrets, and webhooks from this one.

## Secrets

Repository secrets are stored by the provider in
`SPINDLE_SERVER_SECRETS_PROVIDER`:

- `sqlite` (default) keeps them, unencrypted, in `spindle.db`. Treat the
  database and its backups as secret material.
- `openbao` stores them in an OpenBao KV mount through a local OpenBao
  Proxy. Spindle refuses to start if the proxy is unreachable.
  [Secrets With OpenBao](/docs/self-hosting/openbao/) walks through the setup.

Secrets are injected as environment variables, masked in logs, and
withheld from untrusted runs (fork checkouts).

## Logs and artifacts

Each workflow log is written to `SPINDLE_SERVER_LOG_DIR` while it runs,
then archived to every configured artifact store: a directory
(`SPINDLE_ARTIFACT_STORES_DISK_DIR`) and an S3 bucket
(`SPINDLE_ARTIFACT_STORES_S3_BUCKET`, `_REGION`, credentials from the
standard AWS chain). A standalone spindle with no disk dir set falls
back to `SPINDLE_SERVER_LOG_DIR` and warns. `SPINDLE_S3_LOG_BUCKET` is
deprecated in favour of `SPINDLE_ARTIFACT_STORES_S3_BUCKET`.

:::note

The NixOS module sets the S3 bucket to `tangled-logs` by default, so a
standalone spindle tries to upload there. Set
`artifactStores.s3.bucket = ""` to keep logs on disk, or point it at
your own bucket.

:::

To let people follow a run from their terminal, run a `cilogs` SSH
server (see [CI logs over SSH](/docs/self-hosting/knot/#ci-logs-over-ssh))
and set `SPINDLE_SERVER_LOGS_ADDR` (NixOS: `logsAddr`) to its
`host:port`. When a push schedules a pipeline, the spindle answers the
knot's notification with `ssh -t -p <port> <host> <repo DID> <commit>`,
and the knot prints it in the push output.

## Caches

There are two separate caches.

**The Nix binary cache** serves microVM guests. Guests read through a
host proxy from the `SPINDLE_NIX_CACHE_READ_URLS` (plus any workflow
`substituters`) and never hold credentials; paths built in a guest are
uploaded to `SPINDLE_NIX_CACHE_UPLOAD_URL`.
[ncps](https://github.com/kalbasit/ncps) works well, as in the
development stack (`localinfra/pc/services/ncps/run`).

**The CI cache** backs the workflow-level
[`cache`](/docs/spindles/workflows/#cache) field. Set `SPINDLE_CACHE_BACKEND`
to `disk` or `s3`; with it empty, caching is off. Only trusted pipelines
read or write it. Cache metadata, per-owner usage, and limits live in
`spindle.db`; objects are namespaced by repository and never listed
during lookup or cleanup.

## Quotas

`SPINDLE_QUOTA_USER_*` and `SPINDLE_QUOTA_REPO_*` cap what one owner or
one repository can use at a time: `WORKFLOWS`, `VCPUS`, `MEMORY_MIB`,
`DISK_MIB`, `CACHE_STORAGE_MIB`, and `WEBHOOKS`. `0` means unlimited.
`CI_MINUTES_MONTHLY` is different: it caps total workflow minutes per
calendar month (UTC) instead of what runs at once.
Override them per DID at runtime:

```sh
spindle quota set friend.example.com --resource workflows --limit 4
spindle quota usage
spindle ban did:plc:spammer
```

A ban wipes the user's or repository's data on this spindle at the next
startup. The `org.tangled.temp.spindle.quota.*` and `.moderation.*` XRPC
methods do the same for admins remotely.

Spindle can't see the nix cache's garbage collection, so after a gc script
removes nars it should call `org.tangled.temp.spindle.quota.releaseNars` as an
admin with up to 1000 keys like `nar/<hash>.nar.xz` per call, which gives
their cache storage quota back. Unknown keys come back as `unmatched`, so
calling it twice is fine.

A gc of a store backend (local, ssh or daemon nix store) reports store paths
and not nar files. Run `nix-store --gc --print-dead` first to list what will
go, run the gc, then pass those store paths to `releaseNars`, which takes
store paths as well as nar keys.

## OIDC tokens for workflows

A workflow can set `audience:` to receive an OIDC ID token, for example
to authenticate to a cloud provider with workload identity federation.
Only trusted pipelines get one. To enable it, give spindle an EC P-256
key and an issuer URL:

```sh
openssl ecparam -name prime256v1 -genkey -noout -out /var/lib/spindle/oidc.pem
```

```sh
SPINDLE_OIDC_ISSUER=https://spindle.example.com
SPINDLE_OIDC_KEY_PATH=/var/lib/spindle/oidc.pem
```

Spindle serves `/.well-known/openid-configuration` and `/jwks`; the
issuer must be the public origin where those are reachable.
`SPINDLE_OIDC_KEY_ID` defaults to the key's RFC 7638 thumbprint. Issuer
and key path must be set together. In a mill deployment only the mill
mints tokens.

## Mill and executors

One spindle can split into a **mill**, which ingests events and places
jobs, and **executors**, which dial the mill and run them. Set
`SPINDLE_ROLE` to `standalone` (default), `mill`, or `executor`.
Executors advertise `SPINDLE_MILL_SEATS` (default 4) and
`SPINDLE_MILL_LABELS`, which workflows select with `runs_on`. Secrets
reach only the executor that wins a job.

Register each executor on the mill host:

```sh
spindle mill executor token generate --db /var/lib/spindle/spindle.db > exec-a.token
spindle mill executor add --db /var/lib/spindle/spindle.db --token-file exec-a.token --label kvm exec-a
```

On the executor:

```sh
SPINDLE_ROLE=executor
SPINDLE_SERVER_HOSTNAME=exec-a
SPINDLE_MILL_URL=wss://spindle.example.com/mill
SPINDLE_MILL_SHARED_SECRET=<contents of exec-a.token>
SPINDLE_MILL_LABELS=kvm
```

The mill and every executor must share one artifact store
(`SPINDLE_MILL_ARTIFACT_STORE` names it: `disk` on a shared filesystem,
or `s3`). For cached workflows they also need the same cache backend and
the same `SPINDLE_CACHE_STORE_ID`; without a store ID, cache entries are
ignored and workflows run uncached. `spindle mill executor list`,
`revoke`, and `reset-cursor`, and `spindle executor reset-stream`,
recover from lost state.

With the NixOS module, set `role = "mill"` and declare executors under
`mill.executors.<name>` with a `tokenFile` and `labels`. A
`localService` runs that executor on the mill host as
`spindle-executor-<name>`; `localService.generateToken = true` mints the
token for you. A dedicated executor host uses `role = "executor"` and
`executor = { name, millUrl, tokenFile, labels, seats }`.

## Environment reference

Spindle is configured entirely through environment variables.
[Spindle Configuration](/docs/reference/spindle-config/) is the full
reference; the settings most operators touch:

| Variable                             | Default                                           | Meaning                                           |
| ------------------------------------ | ------------------------------------------------- | ------------------------------------------------- |
| `SPINDLE_SERVER_HOSTNAME`            | required                                          | Public hostname; identity is `did:web:<hostname>` |
| `SPINDLE_SERVER_OWNER`               | required for standalone and mill                  | Owner DID, always an admin                        |
| `SPINDLE_SERVER_ADMINS`              | empty                                             | More admin DIDs, comma-separated                  |
| `SPINDLE_SERVER_ADMISSION`           | `closed`                                          | Who else gets CI, `closed` or `open`              |
| `SPINDLE_SERVER_KEY_PATH`            | required for standalone and mill                  | PEM EC P-256 key behind `/.well-known/did.json`   |
| `SPINDLE_SERVER_LOGS_ADDR`           | empty                                             | `host:port` of a `cilogs` server, shown on push   |
| `SPINDLE_SERVER_LISTEN_ADDR`         | `0.0.0.0:6555`                                    | HTTP and XRPC                                     |
| `SPINDLE_SERVER_METRICS_LISTEN_ADDR` | `127.0.0.1:9091`                                  | Prometheus metrics                                |
| `SPINDLE_SERVER_DB_PATH`             | `spindle.db`                                      | SQLite database                                   |
| `SPINDLE_SERVER_REPO_DIR`            | `repos`                                           | Sparse clones                                     |
| `SPINDLE_SERVER_LOG_DIR`             | `/var/log/spindle`                                | Live workflow logs                                |
| `SPINDLE_SERVER_JETSTREAM_ENDPOINT`  | `wss://jetstream1.us-west.bsky.network/subscribe` | Record feed                                       |
| `SPINDLE_SERVER_PLC_URL`             | `https://plc.directory`                           | PLC directory                                     |
| `SPINDLE_SERVER_DEV`                 | `false`                                           | Development mode; disables signature verification |
| `SPINDLE_SERVER_MAX_JOB_COUNT`       | `2`                                               | Pipelines running at once                         |
| `SPINDLE_SERVER_DOCKER_SOCKET`       | empty                                             | Docker socket exposed to workflow containers      |
| `SPINDLE_SERVER_SECRETS_PROVIDER`    | `sqlite`                                          | `sqlite` or `openbao`                             |
| `SPINDLE_LOG_FORMAT`                 | text                                              | `text` or `json`                                  |

**Nixery engine** (`SPINDLE_NIXERY_PIPELINES_`):

| Variable                                            | Default             | Meaning                                               |
| --------------------------------------------------- | ------------------- | ----------------------------------------------------- |
| `SPINDLE_NIXERY_PIPELINES_NIXERY`                   | `nixery.tangled.sh` | Nixery instance                                       |
| `SPINDLE_NIXERY_PIPELINES_WORKFLOW_TIMEOUT`         | `5m`                | Whole-workflow timeout, including the wait for a slot |
| `SPINDLE_NIXERY_PIPELINES_MAX_JOB_MEMORY_MB`        | `6144`              | Memory per workflow container                         |
| `SPINDLE_NIXERY_PIPELINES_MAX_CONCURRENT_WORKFLOWS` | `8`                 | Containers running at once                            |

**MicroVM engine** (`SPINDLE_MICROVM_PIPELINES_`):

| Variable                                                                 | Default         | Meaning                                                                              |
| ------------------------------------------------------------------------ | --------------- | ------------------------------------------------------------------------------------ |
| `IMAGE_DIR`                                                              | none            | Image directory; **required** to use the engine                                      |
| `DEFAULT_IMAGE`                                                          | `nixos-x86_64`  | Image when a workflow sets none                                                      |
| `OVERLAY_DIR`                                                            | system temp dir | Per-workflow writable disks                                                          |
| `ENABLE_KVM`                                                             | `true`          | Hardware acceleration                                                                |
| `WORKFLOW_TIMEOUT`                                                       | `5m`            | Whole-workflow timeout                                                               |
| `AGENT_PORT`                                                             | `10240`         | Host vsock port the guest agent dials                                                |
| `MAX_TOTAL_MEMORY_MIB`, `MAX_TOTAL_VCPUS`, `MAX_TOTAL_DISK_MIB`          | `0`             | Caps across all running microVMs; `0` disables                                       |
| `MAX_WORKFLOW_MEMORY_MIB`, `MAX_WORKFLOW_VCPUS`, `MAX_WORKFLOW_DISK_MIB` | `0`             | Caps per workflow; `0` disables                                                      |
| `AGING_THRESHOLD`                                                        | `30s`           | Wait after which a queued workflow gains priority                                    |
| `ENABLE_CGROUPS`                                                         | `false`         | Put each workflow's QEMU and slirp4netns in its own cgroup                           |
| `CGROUP_PARENT`                                                          | `self`          | Parent cgroup; `self` is the spindle service's own                                   |
| `CGROUP_PIDS_MAX`                                                        | `4096`          | Processes per workflow cgroup                                                        |
| `CGROUP_SWAP_MAX_MIB`                                                    | `0`             | Swap per workflow cgroup; `0` means no swap                                          |
| `CGROUP_CPU_MAX_PERCENT`                                                 | `0`             | CPU quota as a percentage of one core; `0` caps at the VM's vCPUs, negative disables |
| `CGROUP_IO_WEIGHT`                                                       | `0`             | IO weight 1–10000; `0` leaves IO unlimited                                           |
| `CGROUP_SUPERVISOR_MEMORY_MIN_MIB`                                       | `512`           | Memory protected for spindle so it isn't OOM-killed before workflows                 |
| `DEBUG_SSH_ENABLED`                                                      | `false`         | SSH into a failed microVM during a grace period                                      |
| `DEBUG_SSH_LISTEN_ADDR`                                                  | `0.0.0.0:2222`  | Debug SSH listener                                                                   |
| `DEBUG_SSH_GRACE_PERIOD`                                                 | `5m`            | How long a failed VM stays up                                                        |

Without `ENABLE_CGROUPS`, the resource caps are bookkeeping for
scheduling, not enforcement.

**Nix cache** (`SPINDLE_NIX_CACHE_`):

| Variable                                   | Default | Meaning                                                                                                           |
| ------------------------------------------ | ------- | ----------------------------------------------------------------------------------------------------------------- |
| `SPINDLE_NIX_CACHE_READ_URLS`              | empty   | Comma-separated binary caches the guest reads                                                                     |
| `SPINDLE_NIX_CACHE_TRUSTED_PUBLIC_KEYS`    | empty   | Comma-separated keys for those caches                                                                             |
| `SPINDLE_NIX_CACHE_UPLOAD_URL`             | empty   | Where guest-built paths go (`http(s)://`, `ssh://`, `ssh-ng://`, `daemon`, `local`)                               |
| `SPINDLE_NIX_CACHE_REQUIRE_SIGNED_UPLOADS` | `false` | Require uploaded narinfos to be signed by a trusted key. Leave off for caches such as ncps that sign on ingestion |
| `SPINDLE_NIX_CACHE_MAX_STAGED_MIB`         | `5120`  | Staging space for uploads                                                                                         |
| `SPINDLE_NIX_CACHE_MAX_STAGED_OBJECTS`     | `1024`  | Staged objects for uploads                                                                                        |

**CI cache** (`SPINDLE_CACHE_`):

| Variable                              | Default                      | Meaning                                                                                            |
| ------------------------------------- | ---------------------------- | -------------------------------------------------------------------------------------------------- |
| `SPINDLE_CACHE_BACKEND`               | empty (off)                  | `disk` or `s3`                                                                                     |
| `SPINDLE_CACHE_DISK_DIR`              | `cache` next to the database | Directory for `disk`                                                                               |
| `SPINDLE_CACHE_S3_BUCKET`             | none                         | Unversioned bucket; credentials need `s3:GetBucketVersioning` plus object access                   |
| `SPINDLE_CACHE_S3_PREFIX`             | `spindle/cache`              | Key prefix                                                                                         |
| `SPINDLE_CACHE_STORE_ID`              | empty                        | Identity of a physically shared store; set the same value only on mill and executors that share it |
| `SPINDLE_CACHE_RETENTION`             | `720h`                       | Time since last use before deletion; `0` keeps entries forever                                     |
| `SPINDLE_CACHE_PRUNE_INTERVAL`        | `1h`                         | How often expired entries are deleted                                                              |
| `SPINDLE_CACHE_MAX_BYTES_PER_OWNER`   | `10737418240` (10 GiB)       | Per-owner bytes; `0` for no limit                                                                  |
| `SPINDLE_CACHE_MAX_ENTRIES_PER_OWNER` | `1000`                       | Per-owner entries; `0` for no limit                                                                |

In a mill deployment the mill owns cache metadata and pruning, and
executors transfer objects directly. A disk cache must be a shared
filesystem; an S3 cache must use the same endpoint, bucket, and prefix
everywhere. The mill only places cached workflows on executors with a
matching store ID and archive namespace (OS, architecture, and archive
format).

## Troubleshooting

**A repository's pushes never trigger anything.** Check that its owner
is an admin or on the allow-list (or that `SPINDLE_SERVER_ADMISSION` is
`open`) and that neither the repo nor the owner is banned.

**Workflows fail with a missing tool or device.** The error names it;
see Requirements. In containers, the device mounts and capabilities are
the usual cause.

**Every run is slow to start.** The workflow timeout includes waiting
for a slot. Check `SPINDLE_SERVER_MAX_JOB_COUNT`, the microVM budgets,
and quotas with `spindle quota usage`.

[Writing Workflows](/docs/spindles/writing-workflows/) covers the workflow
side, and [Backups and Recovery](/docs/self-hosting/backups/) what to keep.
