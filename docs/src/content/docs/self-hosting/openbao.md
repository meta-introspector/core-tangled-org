---
title: Secrets with OpenBao
description:
  Store spindle repository secrets in OpenBao through a local OpenBao
  Proxy instead of SQLite.
---

By default a spindle keeps repository secrets unencrypted in
`spindle.db`. With the `openbao` provider it stores them in an
[OpenBao](https://openbao.org) KV v2 mount instead, talking to a local
**OpenBao Proxy** that handles authentication. Spindle itself never
holds an OpenBao token.

```sh
SPINDLE_SERVER_SECRETS_PROVIDER=openbao
SPINDLE_SERVER_SECRETS_OPENBAO_PROXY_ADDR=http://127.0.0.1:8200
SPINDLE_SERVER_SECRETS_OPENBAO_MOUNT=spindle
```

The address and mount above are the defaults. On NixOS the same settings
are `services.tangled.spindle.server.secrets.provider`,
`.openbao.proxyAddr`, and `.openbao.mount`.

At startup spindle calls `auth/token/lookup-self` through the proxy,
with a 10-second timeout. If that fails, spindle **refuses to start**.
Once running, a proxy outage makes secret reads fail; a trusted pipeline
whose secrets can't be read runs without them.

## Server setup

You need a running, initialized, unsealed OpenBao server. For a local
trial, `bao server -dev -dev-root-token-id=root` starts an in-memory one
on `http://127.0.0.1:8200`; its data is gone on restart. In production,
run it as a service with persistent storage and keep the unseal and root
keys out of the spindle host.

With `BAO_ADDR` and an admin token set, create the mount, a policy, and
an AppRole for spindle:

```sh
bao secrets enable -path=spindle -version=2 kv

cat > spindle-policy.hcl <<'EOF'
path "spindle/data/*"     { capabilities = ["create", "read", "update", "delete"] }
path "spindle/metadata/*" { capabilities = ["list", "read", "delete", "update"] }
path "auth/token/lookup-self" { capabilities = ["read"] }
EOF
bao policy write spindle spindle-policy.hcl

bao auth enable approle
bao write auth/approle/role/spindle token_policies=spindle token_ttl=1h token_max_ttl=4h

bao read -field=role_id auth/approle/role/spindle/role-id > /etc/openbao/role-id
bao write -f -field=secret_id auth/approle/role/spindle/secret-id > /etc/openbao/secret-id
chmod 600 /etc/openbao/role-id /etc/openbao/secret-id
```

If you change the mount name, change the policy paths to match.

## Proxy setup

Run OpenBao Proxy on the spindle host, listening on loopback only:

```hcl
# /etc/openbao/proxy.hcl
vault {
  address = "https://bao.example.com:8200"
}

auto_auth {
  method "approle" {
    config = {
      role_id_file_path   = "/etc/openbao/role-id"
      secret_id_file_path = "/etc/openbao/secret-id"
      remove_secret_id_file_after_reading = false
    }
  }
}

api_proxy {
  use_auto_auth_token = true
}

listener "tcp" {
  address     = "127.0.0.1:8200"
  tls_disable = true
}
```

```sh
bao proxy -config=/etc/openbao/proxy.hcl
```

Anything that can reach the listener acts with spindle's permissions, so
never bind it to a public address. If the OpenBao server also runs on
this host, give the proxy a different port and set
`SPINDLE_SERVER_SECRETS_OPENBAO_PROXY_ADDR` to it.

## Storage layout

Each secret is one KV entry at `<mount>/repos/<repo>/<KEY>`, where
`<repo>` is the repository DID with `/`, `:`, and `.` replaced by `_`.
The entry holds `value`, `key`, `repo`, `created_at`, and `created_by`.

```sh
$ bao kv get -field=value spindle/repos/did_plc_abc123/DEPLOY_TOKEN
```

Removing a secret deletes its metadata, so every version is gone, not
only the latest. Wiping a repository from the spindle (a ban, or moving
it to another spindle) removes all its entries.

## Troubleshooting

**Spindle exits with `failed to connect to bao proxy`.** The proxy isn't
listening at the configured address, or it hasn't authenticated yet.
Check its log for AppRole errors.

**`permission denied` (403) when adding a secret.** The policy is
missing a path, or names a different mount.

**Secrets list is always empty.** A missing mount answers "no handler
for route", which spindle treats as "no secrets". Check that
`bao secrets list` shows the mount spindle is configured for.

[Secrets](/docs/spindles/secrets/) covers how workflows receive secrets, and
[Backups and Recovery](/docs/self-hosting/backups/) what to back up.
