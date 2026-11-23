---
title: Run a knot
description: Run a knot, the server that stores your git repositories.
---

A knot stores your git repositories. You can run it on NixOS or in a
container. This page is the quick-start guide. If you run into problems
or need a more advanced setup, read the detailed
[knot self-hosting guide](/docs/knots/self-hosting/).

If you already run the Go knot, follow
[Golang to Rust knot migration guide](/docs/upgrading/knot-2/) instead.

## Before you start

You need:

- A Linux machine that stays online.
- A DNS name for the knot, for example `knot.example.com`. Choose a name
  that you will keep, because the knot uses it as its identity.
- Your DID: you can find this in
  [Settings](https://tangled.org/settings#:~:text=Decentralized%20Identifier).
- A reverse proxy, for example Caddy, to give the knot TLS. See
  [Reverse proxy](#reverse-proxy).

Make a master key and keep it in an env file:

```sh
printf 'KNOT_MASTER_KEY=%s\n' "$(openssl rand -base64 32)" > knot.env
chmod 600 knot.env
```

:::caution

Keep a backup copy of the master key on a different machine. If you
lose it, the knot cannot control your repositories.

:::

:::note

New repositories use SHA-256. SHA-256 repositories cannot push to or
fetch from SHA-1 hosts such as GitHub. If you mirror from those hosts,
set `git.object_format = "sha1"` before you make the first repository.
The setting does not change repositories that already exist.

:::

## Run on NixOS

Put `knot.env` at `/etc/knot/knot.env`. Then add the Tangled flake and
enable the `knot-rs` module:

```nix
# flake.nix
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
    environmentFile = "/etc/knot/knot.env";
    settings = {
      server = {
        hostname = "knot.example.com";
        admins = [ "did:plc:yourdid" ];
      };
      atproto.plc_directory = "https://plc.directory";
      lfs.store_path = "/var/lib/knot/lfs";
      contact.email = "your@contact.email";
    };
  };
}
```

The knot listens on `127.0.0.1:5555`. Put it behind a
[reverse proxy](#reverse-proxy).

## Run with Docker

Make a `config.toml`:

```toml
[server]
hostname = "knot.example.com"
admins = ["did:plc:yourdid"]
listen_addr = "[::]:5555"
ssh_host_key_file = "/data/ssh/host_key"

[repo]
scan_path = "/data/repos"

[secrets]
sealed_key_file = "/data/secrets/sealed-keys"
master_key_env = "KNOT_MASTER_KEY"

[atproto]
plc_directory = "https://plc.directory"

[lfs]
store_path = "/data/lfs"

[contact]
email = "you@example.com"
```

Make a `compose.yaml`:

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
      - "2222:2222"
      - "127.0.0.1:5555:5555"
    volumes:
      - ./config.toml:/etc/knot/config.toml:ro
      - ./repos:/data/repos
      - ./secrets:/data/secrets
      - ./ssh:/data/ssh
      - ./lfs:/data/lfs
```

Then start it:

```sh
mkdir -p repos secrets ssh lfs
sudo chown -R 1000:1000 repos secrets ssh lfs
docker compose up -d
```

Put it behind a [reverse proxy](#reverse-proxy).

## Reverse proxy

The proxy terminates TLS and forwards requests to `127.0.0.1:5555`. Do
not add CORS headers at the proxy. Git pushes and LFS uploads can be
large, so be sure to set limits for the request body size
accordingly.

You may also configure the knot to read the client address from the
proxy, in order to rate-limit users individually:

```toml
[xrpc]
trusted_proxy_header = "x-forwarded-for"
trusted_proxies = ["127.0.0.1", "::1"]
```

### Caddy

Caddy passes websocket upgrades automatically, so the config is quite
straight forward:

```text
knot.example.com {
	reverse_proxy 127.0.0.1:5555
}
```

### Nginx

With nginx, you will need to permit websocket connections as well:

```nginx
map $http_upgrade $connection_upgrade {
    default upgrade;
    ''      close;
}

server {
    location / {
        proxy_pass http://127.0.0.1:5555;
        proxy_http_version 1.1;
        proxy_set_header Host $host;
        proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;
        proxy_set_header X-Forwarded-Proto $scheme;
        proxy_set_header Upgrade $http_upgrade;
        proxy_set_header Connection $connection_upgrade;
    }
}
```

## Verify that it works

```sh
curl https://knot.example.com/xrpc/_health
```

`knot-server doctor` checks that relays can crawl the knot:

```sh
knot-server --config /etc/knot/config.toml doctor
```

You can expect to see an output like so:

```text
[ OK ] https://index.tangled.network: status=active seq=… repoCount=…
[FAIL] https://europe.firehose.network: …
```

If you notice that a relay has not picked up your knot, verify that your
reverse proxy is setup correctly, and request a recrawl like so:

```sh
curl -X POST https://index.tangled.network/xrpc/com.atproto.sync.requestCrawl \
  -H 'Content-Type: application/json' \
  -d '{"hostname":"knot.example.com"}'
```

Then, in the Tangled client, go to Settings → Knots and add your knot.
You can now make a repository on it and push to it.

Users clone over SSH on port 2222. To use port 22, see
["Ports, Taylor's version"](/docs/knots/self-hosting/#ports-taylors-version-ha-ha-22-joke).
[Self-hosting](/docs/knots/self-hosting/) explains a knot in detail. [Knot Configuration](/docs/reference/knot-config/) lists
all settings.
