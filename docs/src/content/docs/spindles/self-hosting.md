---
title: Self-hosting
description:
  How a spindle runs and how to configure one, from a single NixOS host
  to a mill with remote executors.
---

A spindle is Tangled's CI runner. It watches the knots of the
repositories it serves, runs their `.tangled/workflows/*.yml` in
microVMs or containers, and serves status and logs over XRPC. This page
is the detailed guide. Read it if you run into problems or need a more
advanced setup. For a quick start, read
[Run a spindle](/docs/self-hosting/spindle/).

## Signing key

The spindle signs with an EC P-256 key that it publishes in its DID
document. It never generates one, so make it once and point
`SPINDLE_SERVER_KEY_PATH` (NixOS: `keyPath`) at it:

```sh
openssl ecparam -name prime256v1 -genkey -noout -out /var/lib/secrets/spindle-key.pem
```

## Requirements

- Linux with KVM for the `microvm` engine, or Docker for the `nixery`
  engine.
- A recent `git`.
- A public hostname with TLS.

## Install on NixOS

Import `nixosModules.spindle` from the Tangled flake:

```nix
{
  imports = [ tangled.nixosModules.spindle ];

  services.tangled.spindle = {
    enable = true;
    server = {
      hostname = "spindle.example.com";
      owner = "did:plc:yourdid";
    };
    keyPath = "/var/lib/secrets/spindle-key.pem";
    contact.email = "admin@spindle.example.com";
    artifactStores.s3.bucket = "";
  };

  systemd.tmpfiles.rules = [
    "L+ /var/lib/spindle/images/nixos - - - - ${tangled.packages.x86_64-linux.spindle-nixos-image}"
  ];
}
```

The module enables the `vhost`, `vsock` and `vhost_vsock` kernel
modules and puts `qemu`, `e2fsprogs`, `slirp4netns`, `iproute2` and
`util-linux` on the service's `PATH`.

Put it behind a [reverse proxy](#reverse-proxy). State lives in `/var/lib/spindle`, and
secrets such as AWS credentials go in `environmentFile`.
[Run a spindle](/docs/self-hosting/spindle/) walks through a first
install.

**Elsewhere.** Build with `nix build .#spindle`, set the environment,
and run `spindle`. There is no container image.

## Reverse proxy

The proxy terminates TLS and forwards requests to port 6555. It must
pass websocket upgrades.

### Caddy

Caddy gets a certificate for the hostname and passes websocket
upgrades automatically.

```text
spindle.example.com {
	reverse_proxy 127.0.0.1:6555
}
```

### Nginx

```nginx
map $http_upgrade $connection_upgrade {
    default upgrade;
    ''      close;
}

server {
    listen 443 ssl;
    listen [::]:443 ssl;
    http2 on;
    server_name spindle.example.com;

    ssl_certificate     /etc/letsencrypt/live/spindle.example.com/fullchain.pem;
    ssl_certificate_key /etc/letsencrypt/live/spindle.example.com/privkey.pem;

    location / {
        proxy_pass http://127.0.0.1:6555;
        proxy_http_version 1.1;
        proxy_set_header Host $host;
        proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;
        proxy_set_header X-Forwarded-Proto $scheme;
        proxy_set_header Upgrade $http_upgrade;
        proxy_set_header Connection $connection_upgrade;
        proxy_buffering off;
        proxy_read_timeout 1h;
    }
}
```

## MicroVM images

Workflows pick an image by name, for example `image: nixos`. Spindle
looks for it in `SPINDLE_MICROVM_PIPELINES_IMAGE_DIR`. The flake builds
`spindle-nixos-image`, `spindle-alpine-image` and
`spindle-almalinux10-image`.

## Admins, admission and repositories

Admins are the owner plus `SPINDLE_SERVER_ADMINS`. With
`SPINDLE_SERVER_ADMISSION=closed` (the default) the spindle serves only
admins and its allow-list; with `open` it serves anyone who isn't
banned.

```sh
spindle allowlist add friend.example.com
spindle invite
```

A repository is served when its manifest names this spindle and its
owner is admitted.

## Secrets

Repository secrets live in `spindle.db` (the default) or in OpenBao
(`SPINDLE_SERVER_SECRETS_PROVIDER=openbao`). They are masked in logs and
withheld from fork runs.

## Logs and artifacts

Logs are written to `SPINDLE_SERVER_LOG_DIR`, then archived to a disk
directory or an S3 bucket. The NixOS module defaults to the
`tangled-logs` bucket; set `artifactStores.s3.bucket = ""` to keep logs
on disk.

## CI logs over SSH

Run a `cilogs` server (`nixosModules.cilogs`) and set
`SPINDLE_SERVER_LOGS_ADDR` to its `host:port`. Pushes then print an
`ssh` command that follows the run.

## Caches

- **Nix binary cache:** microVM guests read from
  `SPINDLE_NIX_CACHE_READ_URLS` and upload to
  `SPINDLE_NIX_CACHE_UPLOAD_URL`. Read URLs are http or https and replace
  cache.nixos.org, so list `https://cache.nixos.org` too or guests build
  everything from source. An upload URL (`http(s)://`, `ssh://`,
  `ssh-ng://`, `local` or `daemon`) is one cache shared by every
  repository, and a workflow can upload any content under any store path
  it names. Every later workflow that reads that cache trusts it, and a
  `local`, `daemon`, `ssh` or `ssh-ng` upload lands in that host's Nix
  store. Only set an upload URL when everyone whose workflows run on the
  spindle is trusted: `SPINDLE_SERVER_ADMISSION=closed` with an
  allow-list of owners you trust. Untrusted runs (forks, patch pulls and
  approved runs) never upload. The spindle logs a warning at startup when
  admission is open and an upload URL is set.
  `SPINDLE_NIX_CACHE_ATTIC_URL` points at an [attic](https://github.com/zhaofengli/attic)
  instead, and gives every repository its own cache there. That is the
  safe choice with open admission. The spindle signs short-lived tokens
  for the repository's cache with the RSA key in
  `SPINDLE_NIX_CACHE_ATTIC_KEY_PATH`, which atticd needs only the public
  half of. Only runs of the repository's own code may push to it. Set it
  or an upload URL, not both.
- **CI cache:** backs the workflow [`cache`](/docs/spindles/workflows/#cache)
  field. Set `SPINDLE_CACHE_BACKEND` to `disk` or `s3`.
  `SPINDLE_CACHE_MAX_BYTES` caps the whole cache: a save that would go
  past it evicts the least recently used entries, and the pruner trims
  back under it after the cap is lowered. Saves still being written can
  go over it for a while. The cap is kept by the spindle holding the
  cache index, the mill in a mill fleet, so set it there. On NixOS, the
  `cache` options set these for the spindle and its local executors.

## Quotas

`SPINDLE_QUOTA_USER_*` and `SPINDLE_QUOTA_REPO_*` cap workflows, CPU,
memory, disk, cache and CI minutes. Override them per user:

```sh
spindle quota set friend.example.com --resource workflows --limit 4
spindle quota usage
spindle ban did:plc:spammer
```

A microVM workflow counts its image's memory. The runner's extra memory
only counts against `SPINDLE_MICROVM_PIPELINES_MAX_TOTAL_MEMORY_MIB`.

The `WORKFLOW_VCPUS`, `WORKFLOW_MEMORY_MIB` and `WORKFLOW_DISK_MIB` limits
cap each workflow on its own and don't change how many run at once. A
workflow has to fit both its repo's and its owner's limits, or it fails
right away. To keep everyone on the 2 vCPU, 4 GiB images and let one repo
use a 6 vCPU, 8 GiB image:

```sh
SPINDLE_QUOTA_REPO_WORKFLOW_VCPUS=2
SPINDLE_QUOTA_REPO_WORKFLOW_MEMORY_MIB=4096
spindle quota set did:plc:bigrepo --resource workflow_vcpus --limit 6
spindle quota set did:plc:bigrepo --resource workflow_memory_mib --limit 8192
```

Set the default on one scope and override that same scope.

## OIDC tokens for workflows

Set `SPINDLE_OIDC_ISSUER` and `SPINDLE_OIDC_KEY_PATH` to give trusted
workflows an OIDC token for their `audience`. [OIDC
federation](/docs/spindles/oidc/#for-operators) covers the key, the
issuer URL and checking it.

## Mill and executors

A spindle can split into a **mill**, which places jobs, and
**executors**, which run them. Set `SPINDLE_ROLE` to `mill` or
`executor`, and register each executor on the mill:

```sh
spindle mill executor token generate --db /var/lib/spindle/spindle.db > exec-a.token
spindle mill executor add --db /var/lib/spindle/spindle.db --token-file exec-a.token --label kvm exec-a
```

The mill and executors must share one artifact store.

## Troubleshooting

- Pushes never trigger anything: check that the owner is admitted and
  not banned.
- A workflow fails with a missing tool or device: install what the error
  names, see Requirements.
- Runs are slow to start: check `SPINDLE_SERVER_MAX_JOB_COUNT` and
  `spindle quota usage`.

[Spindle Configuration](/docs/reference/spindle-config/) lists every
setting.
