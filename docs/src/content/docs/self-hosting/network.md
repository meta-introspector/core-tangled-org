---
title: Network and security
description:
  Ports, reverse proxies, CORS, and the trust boundaries of a
  self-hosted knot, spindle, and read stack.
---

This page lists what each self-hosted service listens on, what must be
public, and how to put it behind a reverse proxy. It also covers what
each service trusts, so you know what an attacker gains by reaching it.

For a knot and a spindle on one host behind Caddy:

```
knot.example.com {
    reverse_proxy 127.0.0.1:5555
}

spindle.example.com {
    header Access-Control-Allow-Origin "https://tangled.org"
    header Access-Control-Allow-Headers "Authorization, Content-Type"
    header Access-Control-Allow-Methods "GET, POST, OPTIONS"
    reverse_proxy 127.0.0.1:6555
}
```

The CORS origin is the web app your users reach the spindle from:
`https://tangled.org`, or your own frontend's origin if you run one.

Open TCP 443 and the knot's SSH port in the firewall, and nothing else.

## Ports

| Service       | Listener                                          | Default                     | Exposure                                              |
| ------------- | ------------------------------------------------- | --------------------------- | ----------------------------------------------------- |
| Knot          | `server.listen_addr`                              | `[::]:5555`                 | Public, through the proxy                             |
| Knot          | `server.ssh_listen_addr`                          | `[::]:2222`                 | Public, directly (SSH can't go through an HTTP proxy) |
| Knot          | `server.internal_listen_addr`                     | `[::1]:5444`                | Only with mTLS enabled; admin clients                 |
| Spindle       | `SPINDLE_SERVER_LISTEN_ADDR`                      | `0.0.0.0:6555`              | Public, through the proxy, with websockets            |
| Spindle       | `SPINDLE_SERVER_METRICS_LISTEN_ADDR`              | `127.0.0.1:9091`            | Private                                               |
| Spindle       | embedded hydrant                                  | unix socket `api.sock`      | Private, only while backfilling                       |
| Spindle       | `SPINDLE_MICROVM_PIPELINES_DEBUG_SSH_LISTEN_ADDR` | `0.0.0.0:2222`              | Only if debug SSH is on                               |
| OpenBao Proxy | its `listener`                                    | your choice                 | Loopback only                                         |
| Bobbin        | `BOBBIN_BIND`                                     | `127.0.0.1:8090,[::1]:8090` | Public, through the proxy                             |
| Gitmirror     | `GITMIRROR_BIND`                                  | `:9001`                     | Private; only bobbin calls it                         |

Spindle's debug SSH and the knot's SSH both default to port 2222. On a
shared host, move one of them.

## Reverse proxies and client addresses

The knot rate-limits by client address. Behind a proxy, tell it which
header carries the address and which proxies to believe; otherwise every
user shares the proxy's bucket.

```toml
[xrpc]
trusted_proxy_header = "x-forwarded-for"
trusted_proxies = ["127.0.0.1", "::1"]
```

The knot reads the header right to left and keys on the first address
`trusted_proxies` doesn't cover, so list every proxy you control
(Cloudflare ranges, a load balancer). With `trusted_proxies` empty it
trusts the header from anyone, which is safe only when the proxy is the
sole route to the knot. Set the header only when a proxy overwrites or
appends it, since clients can forge it otherwise. Set
`BOBBIN_TRUSTED_PROXIES` so bobbin passes the real client address on to
the services it forwards to.

## CORS

Browsers call knots, spindles, and bobbin directly from the frontend's
origin.

- **Knot** answers CORS itself. Don't add headers at the proxy: two
  `Access-Control-Allow-Origin` values make browsers reject the
  response.
- **Spindle** sends no CORS headers. Add them at the proxy, for every
  frontend origin your users use.
- **Bobbin** reads `BOBBIN_CORS_ORIGINS`.

## Trust boundaries

**Authentication is service auth.** Clients present a short-lived JWT
minted by their PDS, naming one method and one audience. Knots and
spindles verify it against the caller's DID document, so they need
outbound access to PLC and to `did:web` hosts.

**SSH keys come from PDSes.** The knot accepts an SSH key for a user
when it matches an `org.tangled.key.sshKey` record with the `auth`
usage in that user's PDS,
cached for an hour. Whoever controls the account can push.

**Outbound requests are filtered.** The knot refuses private, loopback,
and link-local addresses when it fetches DIDs, PDSes, or mirror sources,
so a hostile record can't make it probe your network. Put PDS and PLC on
public addresses.

**Spindle runs untrusted code.** Workflows from members' repositories
run in microVMs (or containers with the nixery engine). Secrets and OIDC
tokens are withheld from untrusted runs such as fork checkouts. Never
set `SPINDLE_SERVER_DEV=true` (it skips signature checks) or
`SPINDLE_SERVER_DOCKER_SOCKET` on a public spindle.

**Admin endpoints.** The knot's `knot-server admin` commands use HTTP
Basic auth on the public listener when `acl.legacy_admin_secret_env` is
set. Use a long random secret, or leave it unset when you don't need
them.

[Self-Hosting a Knot](/knots/self-hosting/) and
[Self-Hosting a Spindle](/spindles/self-hosting/) cover TLS setup, and
[Security Model](/architecture/security/) explains the protocol-level
guarantees.
