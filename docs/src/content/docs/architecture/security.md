---
title: Security model
description:
  Who can write what on Tangled, how services verify callers, how
  outbound fetches and CI are contained, and what you trust each
  operator with.
---

Tangled has no central database to guard. Each write is authorized by
the service that stores it, and every call that acts on your behalf
carries a token signed by your PDS. This page covers who can write what,
how it's checked, and what you trust each operator with. Listener and
firewall setup is in [Network and Security](/docs/self-hosting/network/).

## Who can write what

| Action                                                        | Allowed for                                                                                               | Checked by |
| ------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------- | ---------- |
| Your profile, stars, follows, SSH keys, strings, declarations | You                                                                                                       | Your PDS   |
| Push to a repository                                          | Owner and collaborators                                                                                   | Knot       |
| Open tickets, comment, react, submit patches                  | Depends on the repo's contribution policy: `anyone`, `members` (of the knot) or `collaborators` (default) | Knot       |
| Change a ticket's state                                       | Its author, the owner, or a collaborator                                                                  | Knot       |
| Edit or delete someone else's ticket or comment               | The owner, collaborators and knot admins                                                                  | Knot       |
| Define labels                                                 | The owner                                                                                                 | Knot       |
| Merge a pull request                                          | Owner and collaborators                                                                                   | Knot       |
| Add collaborators, set the contribution policy                | The owner                                                                                                 | Knot       |
| Create a repository on a knot                                 | Knot members and admins, or anyone if `acl.admission = "open"`                                            | Knot       |
| Admit members, ban accounts                                   | Knot admins                                                                                               | Knot       |
| Run CI for a repository                                       | Repos whose owner is a member of the spindle                                                              | Spindle    |

A knot ban (an `org.tangled.knot.block` record) overrides every role. Knot admins can
moderate text in any repository on their knot but can't push to or
administer repositories they don't own.

## Verifying callers

Services check [service-auth](/docs/architecture/data-flow/#service-auth)
tokens: signed by the caller's PDS, addressed to one service (`aud`) and
bound to one method (`lxm`), with a lifetime of at most five minutes. On
a knot, each token's `jti` is accepted once; the replay store is bounded
and refuses new tokens when full rather than forgetting old ones. HTTPS
push tokens are the one exception and may be reused until they expire,
which is why they are bound to `org.tangled.git.receivePack` and the knot's own
DID.

Web's OAuth session asks your PDS only for the `rpc:` permissions it
needs, each scoped to a method and an audience, so web can't obtain
tokens for arbitrary services.

SSH push trusts whatever keys your PDS publishes as
`org.tangled.key.sshKey` with the `auth` usage. A key whose `usages`
lists only `sign` can't push.

Services that call each other use the same mechanism. Deliberi answers
`sh.tangled.identity.resolveCommitters` (which returns verified emails)
only for DIDs listed in `DELIBERI_TRUSTED_SERVICE_DIDS`, and
tranquil-gate only creates organization accounts for tokens bound to
`farm.tranquil.delegation.createAccount`.

## Outbound fetches

Several services fetch URLs that come from records or DID documents,
which anyone can publish. They refuse to be pointed at internal
networks:

- **Knot**: every outbound HTTP request (DID documents, PDS reads, the
  PLC directory) skips any address that is loopback, private (RFC 1918),
  link-local, CGNAT, benchmarking, multicast or an IPv6 unique-local
  address, including IPv4 addresses embedded in IPv6. Hosts that resolve
  only to such addresses fail. Redirects aren't followed and responses
  are capped (16 MiB by default). This can't be turned off.
- **Spindle webhooks**: deliveries refuse private and reserved addresses
  at connect time, which also covers DNS rebinding, and don't follow
  redirects. `SPINDLE_SERVER_DEV=true` disables the check.
- **Knotmirror**: refuses knot endpoints that are private IP literals
  unless `KNOTMIRROR_KNOT_ALLOW_PRIVATE` is set, and requires HTTPS
  unless `KNOTMIRROR_KNOT_REQUIRE_HTTPS=false`.
- **Migrator**: clones private sources itself and hands the knot a
  capability URL on its own git server, so your GitHub token never
  reaches the knot.

## CI sandboxing

A spindle runs code from repositories. Treat every workflow as
untrusted, including one from a project you know.

The microVM engine runs each workflow in its own QEMU VM
(`-sandbox on`), as an unprivileged user. QEMU runs in fresh user,
network and mount namespaces with blackhole routes for every special-use
IPv4 and IPv6 range, and `slirp4netns` gives the namespace outbound-only
access. Guests can reach the internet but not the host or its local
network. DNS goes through a host proxy that filters private answers, and
Nix caches are reached through host proxies, so guests never hold cache
credentials.

Memory, vCPU and disk budgets are bookkeeping unless
`SPINDLE_MICROVM_PIPELINES_ENABLE_CGROUPS` is set. With it, each
workflow gets a cgroup with memory, swap and pids limits, and spindle
protects its own memory so workflows are OOM-killed first. Per-user and
per-repo quotas cap workflows, vCPUs, memory, disk, cache and webhooks.

The Nixery engine runs steps in Docker containers that share the host
kernel, a weaker boundary. Access to the Docker socket amounts to
control of the host. Running spindle itself in a container with host
devices, `NET_ADMIN`, `SYS_ADMIN` or relaxed seccomp doesn't add much
isolation.

A pipeline is **trusted** only when its checkout comes from the target
repository. Untrusted runs, such as a manual run of a fork's commit, get
no secrets, no cache and no OIDC token, and automatic pull-request
triggers ignore forks. Secrets are masked in logs. Debug SSH into a
failed microVM requires a key with push rights to the repository.

## Rate limits

| Where                           | Limit                    | Default                         | Setting                                                          |
| ------------------------------- | ------------------------ | ------------------------------- | ---------------------------------------------------------------- |
| Knot HTTP edge                  | Request rate             | 50/s, burst 200                 | `server.listen_rate_limit_per_second`, `listen_rate_limit_burst` |
| Knot XRPC before authentication | Per peer                 | Burst 20, one more every 100 ms | `xrpc.preauth_burst`, `preauth_refill_ms`                        |
| Knot XRPC concurrency           | Per peer and in total    | 8 and 64                        | `xrpc.per_peer_inflight`, `global_inflight`                      |
| Knot writes                     | Per account              | Burst 30, one more every 500 ms | `repo.write_burst`, `write_refill_ms`                            |
| Knot record storage             | Per repository           | 1 GiB of live text              | `social.repo_budget_bytes`                                       |
| Knot key reservations           | Per account and in total | 32 and 256                      | `xrpc.per_actor_reservations`, `max_pending_reservations`        |

Over a limit, the knot answers HTTP 429. Behind a reverse proxy, set
`xrpc.trusted_proxy_header` and `xrpc.trusted_proxies`, or every client
shares the proxy's bucket. Bobbin forwards the real client address to
knots and knotmirror only for peers in its own trusted list, and the knot
must list bobbin in turn.

## What you trust each operator with

| Operator                        | Can                                                                                                                                                                                                                                         |
| ------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Your PDS host                   | Everything you can: write any record as you, mint service-auth tokens, publish SSH keys that push to your repositories                                                                                                                      |
| A knot operator                 | Hold the rotation and signing key of every repo DID it minted: rewrite those DID documents, sign records in repo accounts, set `x-tngl-editor` to anyone, rewrite git history. Lose the master key and nobody controls those DIDs any more. |
| A spindle operator              | Read your repository secrets and code, alter CI results, and issue OIDC tokens under its issuer                                                                                                                                             |
| The web operator                | Serve the code that holds your OAuth session in the browser, so act as you within the permissions you granted                                                                                                                               |
| The bobbin and hydrant operator | Decide what you see: omit or misorder records. They can't write in your name.                                                                                                                                                               |
| Deliberi's operator             | See your email addresses and notification history                                                                                                                                                                                           |
| The migrator's operator         | Hold your GitHub token for up to an hour, encrypted with `MIGRATOR_MASTER_KEY`                                                                                                                                                              |

[Attestations](/docs/architecture/data-model/#attestations) exist to limit a
knot's power to put words in your mouth: a record you wrote is backed by
a record in your own PDS. Nothing checks them yet.

Commit signatures aren't verified. A commit's author name and email are
whatever the pusher's git client wrote.

[Identity and Repository DIDs](/docs/architecture/identity/) explains who
holds which key. [Backups and Recovery](/docs/self-hosting/backups/) covers
protecting a knot's master key.
