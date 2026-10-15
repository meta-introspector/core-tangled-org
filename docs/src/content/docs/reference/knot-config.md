---
title: Knot configuration
description:
  Every knot-server setting, with its environment variable and default.
---

The knot (`knot-server`, from `knot2/`) reads one TOML file, by default
`/etc/knot/config.toml`, or the path given with `--config`. Every key
also has a `KNOT_*` environment variable, and **environment variables
win over the file**.

A minimal config sets the required keys:

```toml
[server]
hostname = "knot.example.com"
admins = ["did:plc:yourdid"]
ssh_host_key_file = "/var/lib/knot/ssh_host_key"

[repo]
scan_path = "/var/lib/knot/repos"

[secrets]
sealed_key_file = "/var/lib/knot/sealed-keys"
master_key_env = "KNOT_MASTER_KEY"

[atproto]
plc_directory = "https://plc.directory"
```

`knot-server config-template` prints the full commented template (the
same content as
[`knot2/example.toml`](https://tangled.org/tangled.org/core/blob/master/knot2/example.toml)).
`knot-server validate` loads the config and checks the runtime
environment (paths, permissions) without starting the server; add
`--config-only` to skip the environment checks.

The host key and the sealed store are created on demand.
`repo.scan_path` and `lfs.store_path` must already exist and be
writable, or the knot refuses to start.

:::caution

Back up the master key away from the server. Without it the sealed store
can't be opened, and the knot can no longer sign for any repo DID it
hosts. Git data stays readable.

::: Sizes are in bytes and durations in the unit named by the key suffix
(`_ms`, `_secs`).

## `[server]`

| Key                               | Env var                                | Default               | Description                                                                                                                                           |
| --------------------------------- | -------------------------------------- | --------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------- |
| `hostname`                        | `KNOT_HOSTNAME`                        | required              | Public hostname. The knot's identity becomes `did:web:<hostname>`, served at `/.well-known/did.json`.                                                 |
| `admins`                          | `KNOT_ADMINS`                          | required              | Admin DIDs. The first entry is the knot owner. As an env var, comma-separated.                                                                        |
| `listen_addr`                     | `KNOT_LISTEN_ADDR`                     | `[::]:5555`           | HTTP listener for XRPC, smart HTTP git, LFS and the homepage.                                                                                         |
| `listen_header_timeout_ms`        | `KNOT_LISTEN_HEADER_TIMEOUT_MS`        | `10000`               | Time allowed to receive request headers.                                                                                                              |
| `listen_idle_timeout_ms`          | `KNOT_LISTEN_IDLE_TIMEOUT_MS`          | `60000`               | Idle keep-alive connection timeout.                                                                                                                   |
| `listen_max_connections`          | `KNOT_LISTEN_MAX_CONNECTIONS`          | `1024`                | Maximum concurrent HTTP connections.                                                                                                                  |
| `listen_rate_limit_per_second`    | `KNOT_LISTEN_RATE_LIMIT_PER_SECOND`    | `50`                  | New-connection rate limit per second.                                                                                                                 |
| `listen_rate_limit_burst`         | `KNOT_LISTEN_RATE_LIMIT_BURST`         | `200`                 | Burst allowance for the connection rate limit.                                                                                                        |
| `listen_max_inflight_requests`    | `KNOT_LISTEN_MAX_INFLIGHT_REQUESTS`    | `1024`                | Maximum HTTP requests in flight across the listener.                                                                                                  |
| `listen_request_timeout_ms`       | `KNOT_LISTEN_REQUEST_TIMEOUT_MS`       | `60000`               | Overall timeout for ordinary requests.                                                                                                                |
| `listen_body_timeout_ms`          | `KNOT_LISTEN_BODY_TIMEOUT_MS`          | `30000`               | Time allowed to receive a request body.                                                                                                               |
| `listen_write_request_timeout_ms` | `KNOT_LISTEN_WRITE_REQUEST_TIMEOUT_MS` | `1800000`             | Timeout for long write requests such as pushes over HTTP. Must be greater than zero.                                                                  |
| `internal_listen_addr`            | `KNOT_INTERNAL_LISTEN_ADDR`            | `[::1]:5444`          | Internal admin listener. Only used when `tls.mtls_enabled` is true.                                                                                   |
| `ssh_listen_addr`                 | `KNOT_SSH_LISTEN_ADDR`                 | `[::]:2222`           | In-process SSH listener for git and LFS. No system `sshd` is involved.                                                                                |
| `ssh_host_key_file`               | `KNOT_SSH_HOST_KEY_FILE`               | required              | SSH host key path. Created on first start if missing.                                                                                                 |
| `ssh_max_pack_bytes`              | `KNOT_SSH_MAX_PACK_BYTES`              | `8589934592`          | Largest pack accepted in one SSH push (8 GiB).                                                                                                        |
| `appview_endpoint`                | `KNOT_APPVIEW_ENDPOINT`                | `https://tangled.org` | Base URL of the web app, used only to build links in push messages, such as the "Open pull request" link. Set your own frontend's URL if you run one. |

## `[tls]`

| Key                   | Env var                        | Default | Description                                                                                |
| --------------------- | ------------------------------ | ------- | ------------------------------------------------------------------------------------------ |
| `cert_path`           | `KNOT_TLS_CERT_PATH`           | unset   | PEM certificate for terminating TLS on the knot itself.                                    |
| `key_path`            | `KNOT_TLS_KEY_PATH`            | unset   | PEM private key matching `cert_path`.                                                      |
| `http3`               | `KNOT_TLS_HTTP3`               | `true`  | Serve HTTP/3 (QUIC) when the knot terminates TLS.                                          |
| `acme_enabled`        | `KNOT_TLS_ACME_ENABLED`        | `false` | Obtain certificates with ACME (TLS-ALPN-01 on port 443) instead of `cert_path`/`key_path`. |
| `acme_cache_dir`      | `KNOT_TLS_ACME_CACHE_DIR`      | unset   | Directory where ACME account and certificate state is cached.                              |
| `acme_contact`        | `KNOT_TLS_ACME_CONTACT`        | unset   | Contact email sent to the ACME directory.                                                  |
| `acme_staging`        | `KNOT_TLS_ACME_STAGING`        | `false` | Use the ACME staging directory, for testing.                                               |
| `mtls_enabled`        | `KNOT_TLS_MTLS_ENABLED`        | `false` | Enable the mutual-TLS admin listener on `internal_listen_addr`.                            |
| `mtls_client_ca_path` | `KNOT_TLS_MTLS_CLIENT_CA_PATH` | unset   | CA bundle that client certificates must chain to.                                          |
| `mtls_admin_spki_pin` | `KNOT_TLS_MTLS_ADMIN_SPKI_PIN` | unset   | SPKI pin of the admin client certificate.                                                  |

## `[acl]`

| Key                       | Env var                        | Default  | Description                                                                                                                                                                                            |
| ------------------------- | ------------------------------ | -------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `admission`               | `KNOT_ADMISSION`               | `closed` | `closed`: an admin must add each member before they can create repos. `open`: any account not on the blocklist can create repos.                                                                       |
| `legacy_admin_secret_env` | `KNOT_LEGACY_ADMIN_SECRET_ENV` | unset    | Name of an env var holding a shared secret. When set, the knot admits Basic Auth under the power of first DID in `server.admins` (like, according to the Knot it's that first admin performing a given action) on `com.atproto.repo.createRecord` / `deleteRecord` for `org.tangled.knot.member` and `org.tangled.knot.block`, and serves `org.tangled.temp.server.createInviteCode`. `knot-server admin` uses it. Unset disables the shared-secret path. |

## `[repo]`

| Key                   | Env var                     | Default         | Description                                                                               |
| --------------------- | --------------------------- | --------------- | ----------------------------------------------------------------------------------------- |
| `scan_path`           | `KNOT_SCAN_PATH`            | required        | Root of all repositories and the knot's meta-repo. Must exist and be writable at startup. |
| `default_branch`      | `KNOT_DEFAULT_BRANCH`       | `main`          | Default branch for new repositories.                                                      |
| `contribution_policy` | `KNOT_CONTRIBUTION_POLICY`  | `collaborators` | Default contribution policy for new repositories: `anyone`, `members` or `collaborators`. |
| `write_burst`         | `KNOT_REPO_WRITE_BURST`     | `30`            | Per-account burst allowance for authenticated writes.                                     |
| `write_refill_ms`     | `KNOT_REPO_WRITE_REFILL_MS` | `500`           | Refill interval for the per-account write bucket.                                         |

## `[git]`

| Key             | Env var                  | Default              | Description                                                                                |
| --------------- | ------------------------ | -------------------- | ------------------------------------------------------------------------------------------ |
| `user_name`     | `KNOT_GIT_USER_NAME`     | `Tangled`            | Committer name on merge commits the knot creates.                                          |
| `user_email`    | `KNOT_GIT_USER_EMAIL`    | `noreply@tangled.sh` | Committer email on merge commits the knot creates.                                         |
| `object_format` | `KNOT_GIT_OBJECT_FORMAT` | `sha256`             | Object format for new repositories: `sha256` or `sha1`. Existing repositories keep theirs. |

## `[secrets]`

| Key               | Env var                | Default  | Description                                                                                      |
| ----------------- | ---------------------- | -------- | ------------------------------------------------------------------------------------------------ |
| `sealed_key_file` | `KNOT_SEALED_KEY_FILE` | required | Sealed key store holding the per-repo signing keys. Created on demand.                           |
| `master_key_env`  | `KNOT_MASTER_KEY_ENV`  | required | Name of the env var holding the master key (32 random bytes, base64), usually `KNOT_MASTER_KEY`. |

## `[http]`

| Key                       | Env var                             | Default    | Description                                                                                                                                                   |
| ------------------------- | ----------------------------------- | ---------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `connect_timeout_ms`      | `KNOT_HTTP_CONNECT_TIMEOUT_MS`      | `5000`     | Connect timeout for outbound requests (PLC, PDSes, fork and import sources).                                                                                  |
| `read_timeout_ms`         | `KNOT_HTTP_READ_TIMEOUT_MS`         | `30000`    | Read timeout for outbound requests.                                                                                                                           |
| `request_timeout_ms`      | `KNOT_HTTP_REQUEST_TIMEOUT_MS`      | `60000`    | Overall timeout for outbound requests.                                                                                                                        |
| `max_response_bytes`      | `KNOT_HTTP_MAX_RESPONSE_BYTES`      | `16777216` | Largest outbound response body the knot reads.                                                                                                                |
| `block_private_addresses` | `KNOT_HTTP_BLOCK_PRIVATE_ADDRESSES` | `true`     | Refuse outbound requests to loopback, private and other non-public addresses. Turn this off only for a local dev stack where every name resolves to loopback. |

## `[atproto]`

| Key                 | Env var                  | Default  | Description                                                                                                                  |
| ------------------- | ------------------------ | -------- | ---------------------------------------------------------------------------------------------------------------------------- |
| `plc_directory`     | `KNOT_PLC_DIRECTORY`     | required | PLC directory URL, for example `https://plc.directory`. Deliberately has no default.                                         |
| `repo_signing_keys` | `KNOT_REPO_SIGNING_KEYS` | unset    | Path to a `repo-signing-keys.json` archive from `knot-migrate`. Its Go-era per-repo keys are ingested into the sealed store. |

## `[xrpc]`

| Key                            | Env var                                  | Default      | Description                                                                                                                                                                                                   |
| ------------------------------ | ---------------------------------------- | ------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `max_body_bytes`               | `KNOT_XRPC_MAX_BODY_BYTES`               | `65536`      | General XRPC request body limit.                                                                                                                                                                              |
| `max_response_bytes`           | `KNOT_XRPC_MAX_RESPONSE_BYTES`           | `5242880`    | General XRPC response size limit.                                                                                                                                                                             |
| `max_archive_bytes`            | `KNOT_XRPC_MAX_ARCHIVE_BYTES`            | `1073741824` | Upper bound on one archive across `org.tangled.git.getArchive`, `git archive --remote` and the smart HTTP archive route.                                                                                      |
| `tree_last_commit_budget_ms`   | `KNOT_XRPC_TREE_LAST_COMMIT_BUDGET_MS`   | `300`        | Time budget for finding last-commit info in tree listings.                                                                                                                                                    |
| `blob_last_commit_budget_ms`   | `KNOT_XRPC_BLOB_LAST_COMMIT_BUDGET_MS`   | `2000`       | Time budget for finding last-commit info for a blob.                                                                                                                                                          |
| `languages_budget_ms`          | `KNOT_XRPC_LANGUAGES_BUDGET_MS`          | `1000`       | Time budget for language statistics.                                                                                                                                                                          |
| `max_patch_bytes`              | `KNOT_XRPC_MAX_PATCH_BYTES`              | `16777216`   | Body limit for `mergeCheck`, whose patch payloads exceed the general limit.                                                                                                                                   |
| `max_patch_decompressed_bytes` | `KNOT_XRPC_MAX_PATCH_DECOMPRESSED_BYTES` | `134217728`  | Limit on the decompressed size of a patch the merge procedures parse.                                                                                                                                         |
| `preauth_burst`                | `KNOT_XRPC_PREAUTH_BURST`                | `20`         | Per-peer burst for requests before authentication.                                                                                                                                                            |
| `preauth_refill_ms`            | `KNOT_XRPC_PREAUTH_REFILL_MS`            | `100`        | Refill interval for the per-peer pre-auth bucket.                                                                                                                                                             |
| `per_peer_inflight`            | `KNOT_XRPC_PER_PEER_INFLIGHT`            | `8`          | Concurrent pre-auth requests per peer.                                                                                                                                                                        |
| `global_inflight`              | `KNOT_XRPC_GLOBAL_INFLIGHT`              | `64`         | Concurrent pre-auth requests across all peers. Excess requests are shed.                                                                                                                                      |
| `max_pending_reservations`     | `KNOT_XRPC_MAX_PENDING_RESERVATIONS`     | `256`        | Knot-wide limit on reserved repo keys awaiting `createRepo`.                                                                                                                                                  |
| `per_actor_reservations`       | `KNOT_XRPC_PER_ACTOR_RESERVATIONS`       | `32`         | Per-account limit on reserved repo keys.                                                                                                                                                                      |
| `reservation_ttl_secs`         | `KNOT_XRPC_RESERVATION_TTL_SECS`         | `3600`       | How long a reserved key is held before it lapses and is reclaimed.                                                                                                                                            |
| `fork_max_pack_bytes`          | `KNOT_XRPC_FORK_MAX_PACK_BYTES`          | `1073741824` | Largest pack fetched when creating a fork.                                                                                                                                                                    |
| `import_max_pack_bytes`        | `KNOT_XRPC_IMPORT_MAX_PACK_BYTES`        | `268435456`  | Largest pack fetched when importing from an external URL.                                                                                                                                                     |
| `fork_fetch_timeout_ms`        | `KNOT_XRPC_FORK_FETCH_TIMEOUT_MS`        | `600000`     | Timeout for the fork or import fetch.                                                                                                                                                                         |
| `trusted_proxy_header`         | `KNOT_XRPC_TRUSTED_PROXY_HEADER`         | unset        | Header a trusted reverse proxy appends the client address to, such as `x-forwarded-for`. Leave unset when the knot is exposed directly; clients can forge it otherwise.                                       |
| `trusted_proxies`              | `KNOT_XRPC_TRUSTED_PROXIES`              | `[]`         | Proxy IPs or CIDRs whose header the knot honors. The knot reads at most 32 hops. Empty honors the header from every peer, which is safe only if all traffic passes the proxy. As an env var, comma-separated. |
| `events_replay_buffer`         | `KNOT_XRPC_EVENTS_REPLAY_BUFFER`         | `4096`       | Firehose events kept for cursor replay.                                                                                                                                                                       |
| `events_replay_bytes`          | `KNOT_XRPC_EVENTS_REPLAY_BYTES`          | `67108864`   | Byte cap on the firehose replay buffer.                                                                                                                                                                       |
| `events_max_subscribers`       | `KNOT_XRPC_EVENTS_MAX_SUBSCRIBERS`       | `256`        | Maximum concurrent `subscribeRepos` subscribers.                                                                                                                                                              |
| `events_max_per_peer`          | `KNOT_XRPC_EVENTS_MAX_PER_PEER`          | `8`          | Maximum `subscribeRepos` subscriptions per peer.                                                                                                                                                              |

## `[maintenance]`

| Key                       | Env var                                    | Default    | Description                                                         |
| ------------------------- | ------------------------------------------ | ---------- | ------------------------------------------------------------------- |
| `enabled`                 | `KNOT_MAINTENANCE_ENABLED`                 | `true`     | Run background git maintenance.                                     |
| `commit_graph`            | `KNOT_MAINTENANCE_COMMIT_GRAPH`            | `true`     | Write commit-graph files.                                           |
| `multi_pack_index`        | `KNOT_MAINTENANCE_MULTI_PACK_INDEX`        | `true`     | Write multi-pack indexes.                                           |
| `bitmap`                  | `KNOT_MAINTENANCE_BITMAP`                  | `true`     | Write reachability bitmaps.                                         |
| `interval_secs`           | `KNOT_MAINTENANCE_INTERVAL_SECS`           | `21600`    | Maintenance interval (6 hours).                                     |
| `repack_max_objects`      | `KNOT_MAINTENANCE_REPACK_MAX_OBJECTS`      | `16000000` | Skip repacking repositories with more objects than this.            |
| `repack_geometric_factor` | `KNOT_MAINTENANCE_REPACK_GEOMETRIC_FACTOR` | `2`        | Geometric repack factor.                                            |
| `prune_grace_secs`        | `KNOT_MAINTENANCE_PRUNE_GRACE_SECS`        | `1209600`  | Unreachable objects younger than this are kept (14 days).           |
| `reflog_expire_secs`      | `KNOT_MAINTENANCE_REFLOG_EXPIRE_SECS`      | `7776000`  | Reflog expiry (90 days).                                            |
| `large_push_bytes`        | `KNOT_MAINTENANCE_LARGE_PUSH_BYTES`        | `52428800` | A push larger than this counts as large for maintenance scheduling. |

## `[pack_cache]`

| Key               | Env var                           | Default      | Description                                           |
| ----------------- | --------------------------------- | ------------ | ----------------------------------------------------- |
| `enabled`         | `KNOT_PACK_CACHE_ENABLED`         | `true`       | Cache generated packs for repeated identical fetches. |
| `ttl_secs`        | `KNOT_PACK_CACHE_TTL_SECS`        | `60`         | Lifetime of a cached pack.                            |
| `max_entry_bytes` | `KNOT_PACK_CACHE_MAX_ENTRY_BYTES` | `67108864`   | Largest single cached pack.                           |
| `max_total_bytes` | `KNOT_PACK_CACHE_MAX_TOTAL_BYTES` | `2147483648` | Total pack cache size.                                |

## `[pack]`

| Key                          | Env var                                | Default       | Description                                      |
| ---------------------------- | -------------------------------------- | ------------- | ------------------------------------------------ |
| `max_objects`                | `KNOT_PACK_MAX_OBJECTS`                | `16000000`    | Most objects in one generated pack.              |
| `max_total_bytes`            | `KNOT_PACK_MAX_TOTAL_BYTES`            | `68719476736` | Largest generated pack (64 GiB).                 |
| `selection_max_objects`      | `KNOT_PACK_SELECTION_MAX_OBJECTS`      | `16000000`    | Most objects walked when selecting what to send. |
| `selection_time_budget_secs` | `KNOT_PACK_SELECTION_TIME_BUDGET_SECS` | `600`         | Time budget for object selection.                |

## `[lfs]`

| Key                      | Env var                           | Default      | Description                                                                       |
| ------------------------ | --------------------------------- | ------------ | --------------------------------------------------------------------------------- |
| `store_path`             | `KNOT_LFS_STORE_PATH`             | unset        | Git LFS store directory. LFS is disabled while unset. Must exist and be writable. |
| `max_object_bytes`       | `KNOT_LFS_MAX_OBJECT_BYTES`       | `5368709120` | Largest LFS object (5 GiB).                                                       |
| `free_space_floor_bytes` | `KNOT_LFS_FREE_SPACE_FLOOR_BYTES` | `1073741824` | Uploads are refused when free disk space drops below this.                        |
| `gc_grace_secs`          | `KNOT_LFS_GC_GRACE_SECS`          | `1209600`    | Unreferenced LFS objects younger than this are kept.                              |
| `gc_interval_secs`       | `KNOT_LFS_GC_INTERVAL_SECS`       | `21600`      | LFS garbage collection interval.                                                  |
| `max_ssh_transfers`      | `KNOT_LFS_MAX_SSH_TRANSFERS`      | `16`         | Concurrent LFS transfers over SSH.                                                |
| `max_http_downloads`     | `KNOT_LFS_MAX_HTTP_DOWNLOADS`     | `64`         | Concurrent LFS downloads over HTTP.                                               |

## `[social]`

| Key                 | Env var                         | Default      | Description                                                                                                                                                                   |
| ------------------- | ------------------------------- | ------------ | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `repo_budget_bytes` | `KNOT_SOCIAL_REPO_BUDGET_BYTES` | `1073741824` | Byte budget for live record text per repository, across all collections the knot stores. Edits swap old bytes for new; deletes free them. A write past the budget gets `429`. |

## `[keyfill]`

| Key                    | Env var                             | Default | Description                                                                                                |
| ---------------------- | ----------------------------------- | ------- | ---------------------------------------------------------------------------------------------------------- |
| `key_budget_mib`       | `KNOT_KEYFILL_KEY_BUDGET_MIB`       | `64`    | Memory budget for cached SSH keys read from PDSes.                                                         |
| `ttl_secs`             | `KNOT_KEYFILL_TTL_SECS`             | `3600`  | How long a fetched SSH key set stays valid.                                                                |
| `reprieve_retry_secs`  | `KNOT_KEYFILL_REPRIEVE_RETRY_SECS`  | `300`   | Retry interval when a PDS can't be reached to refresh keys.                                                |
| `reprieve_budget_secs` | `KNOT_KEYFILL_REPRIEVE_BUDGET_SECS` | `21600` | How long cached keys keep working while the PDS stays unreachable. Must be at least `reprieve_retry_secs`. |

## `[resources]`

| Key                | Env var                 | Default | Description                                               |
| ------------------ | ----------------------- | ------- | --------------------------------------------------------- |
| `max_threads`      | `KNOT_MAX_THREADS`      | `0`     | Worker thread cap. `0` sizes from the host, cgroup-aware. |
| `max_memory_bytes` | `KNOT_MAX_MEMORY_BYTES` | `0`     | Memory cap. `0` sizes from the host, cgroup-aware.        |

## `[homepage]`

| Key       | Env var                 | Default | Description                                                        |
| --------- | ----------------------- | ------- | ------------------------------------------------------------------ |
| `enabled` | `KNOT_HOMEPAGE_ENABLED` | `true`  | Serve an HTML homepage at `/`.                                     |
| `path`    | `KNOT_HOMEPAGE_PATH`    | unset   | Custom HTML file for the homepage. Unset serves the built-in page. |

## `[ci]`

| Key         | Env var             | Default | Description                                                                                                |
| ----------- | ------------------- | ------- | ---------------------------------------------------------------------------------------------------------- |
| `logs_addr` | `KNOT_CI_LOGS_ADDR` | unset   | `host:port` of an SSH endpoint for browsing CI logs. When set, push output includes an `ssh -t -p …` hint. |

## `[messages]`

The `[messages.push]`, `[messages.fetch]`, `[messages.reject]`,
`[messages.ssh]`, `[messages.http]` and `[messages.lfs]` tables hold the
text the knot shows git clients: the push acknowledgement, the "Open
pull request for this branch" link, the SSH greeting, rejection reasons,
and LFS errors. Each key also has an env var (for example
`messages.push.ack` is `KNOT_MESSAGES_PUSH_ACK`). Placeholders such as
`{knot}`, `{refs}`, `{url}` and `{error}` are filled in at runtime. Run
`knot-server config-template` to see every key and its default text.

```toml
[messages.fetch]
motd = ["Thanks for using {knot}!"]
```

## NixOS module

`services.tangled.knot-rs` renders `settings` to `/etc/knot/config.toml`
and validates it at build time. It changes a few defaults:
`server.listen_addr` is `127.0.0.1:5555`, and `sealed_key_file` and
`ssh_host_key_file` default to files under `stateDir` (`/var/lib/knot`).
`environmentFile` is required and holds `KNOT_MASTER_KEY`; any `KNOT_*`
variable it sets overrides `settings`.

[Self-Hosting a Knot](/knots/self-hosting/) walks through a first
install, and [Network and Security](/self-hosting/network/) covers
proxies and ports.
