---
title: Knot configuration
description: knot-server configuration keys, environment variables and defaults.
---

`knot-server` reads TOML from the file given with `--config` (or `KNOT_CONFIG`), then from `/etc/knot/config.toml`. Each key also has a `KNOT_*` environment variable, and environment variables take precedence over both files. Sizes are in bytes; durations are in the unit named by the key suffix (`_ms`, `_secs`).

## `[server]`

### `server.hostname`

Public hostname. The knot's identity is `did:web:<hostname>`.

- Env var: `KNOT_HOSTNAME`
- Default: required

### `server.admins`

Admin DIDs. The first entry is the knot's service owner. Comma-separated as an env var.

- Env var: `KNOT_ADMINS`
- Default: required

### `server.listen_addr`

HTTP listen address for XRPC, smart HTTP git, LFS and the homepage.

- Env var: `KNOT_LISTEN_ADDR`
- Default: `[::]:5555`

### `server.listen_header_timeout_ms`

Time allowed to receive request headers.

- Env var: `KNOT_LISTEN_HEADER_TIMEOUT_MS`
- Default: `10000`

### `server.listen_idle_timeout_ms`

Idle connection timeout. Must be at least `listen_header_timeout_ms`.

- Env var: `KNOT_LISTEN_IDLE_TIMEOUT_MS`
- Default: `60000`

### `server.listen_max_connections`

Maximum concurrent HTTP connections.

- Env var: `KNOT_LISTEN_MAX_CONNECTIONS`
- Default: `1024`

### `server.listen_rate_limit_per_second`

HTTP request rate limit per client IP.

- Env var: `KNOT_LISTEN_RATE_LIMIT_PER_SECOND`
- Default: `50`

### `server.listen_rate_limit_burst`

Burst size for the per-client-IP request rate limit.

- Env var: `KNOT_LISTEN_RATE_LIMIT_BURST`
- Default: `200`

### `server.listen_max_inflight_requests`

Maximum HTTP requests in flight. Excess requests get `503`.

- Env var: `KNOT_LISTEN_MAX_INFLIGHT_REQUESTS`
- Default: `1024`

### `server.listen_request_timeout_ms`

Timeout for an HTTP request, except streaming writes.

- Env var: `KNOT_LISTEN_REQUEST_TIMEOUT_MS`
- Default: `60000`

### `server.listen_body_timeout_ms`

Inactivity timeout while reading a request body.

- Env var: `KNOT_LISTEN_BODY_TIMEOUT_MS`
- Default: `30000`

### `server.listen_write_request_timeout_ms`

Timeout for streaming writes: `git-receive-pack` POSTs and LFS object PUTs.

- Env var: `KNOT_LISTEN_WRITE_REQUEST_TIMEOUT_MS`
- Default: `1800000`

### `server.internal_listen_addr`

Listen address of the mTLS admin listener. Used only when `tls.mtls_enabled` is set.

- Env var: `KNOT_INTERNAL_LISTEN_ADDR`
- Default: `[::1]:5444`

### `server.ssh_listen_addr`

Listen address of the built-in SSH server for git and LFS.

- Env var: `KNOT_SSH_LISTEN_ADDR`
- Default: `[::]:2222`

### `server.ssh_host_key_file`

SSH host key path. Absolute. Generated on start if absent.

- Env var: `KNOT_SSH_HOST_KEY_FILE`
- Default: required

### `server.ssh_max_pack_bytes`

Largest pack accepted in one SSH push.

- Env var: `KNOT_SSH_MAX_PACK_BYTES`
- Default: `8589934592`

### `server.ssh_max_inflight_per_peer`

Maximum number of SSH git operations that one client address can run at the same time.

- Env var: `KNOT_SSH_MAX_INFLIGHT_PER_PEER`
- Default: `4`

### `server.ssh_proxy_protocol_from`

IPs or CIDR blocks allowed to send a PROXY protocol v1 header on SSH connections. SSH rate limits then key on the header's source address. Comma-separated as an env var.

- Env var: `KNOT_SSH_PROXY_PROTOCOL_FROM`
- Default: `[]`

### `server.appview_endpoint`

Base URL of the appview, used to build links in push messages.

- Env var: `KNOT_APPVIEW_ENDPOINT`
- Default: `https://tangled.org`

## `[tls]`

### `tls.cert_path`

PEM certificate chain for TLS on the knot. Absolute. Set together with `key_path`.

- Env var: `KNOT_TLS_CERT_PATH`
- Default: unset

### `tls.key_path`

PEM private key for `cert_path`. Absolute.

- Env var: `KNOT_TLS_KEY_PATH`
- Default: unset

### `tls.http3`

Serve HTTP/3 over QUIC when the knot has a certificate.

- Env var: `KNOT_TLS_HTTP3`
- Default: `true`

### `tls.acme_enabled`

Obtain the certificate over ACME (TLS-ALPN-01). Can't combine with `cert_path`/`key_path`.

- Env var: `KNOT_TLS_ACME_ENABLED`
- Default: `false`

### `tls.acme_cache_dir`

ACME account and certificate cache directory. Absolute. Required with `acme_enabled`.

- Env var: `KNOT_TLS_ACME_CACHE_DIR`
- Default: unset

### `tls.acme_contact`

Contact email for the ACME account. Required with `acme_enabled`.

- Env var: `KNOT_TLS_ACME_CONTACT`
- Default: unset

### `tls.acme_staging`

Use the Let's Encrypt staging directory.

- Env var: `KNOT_TLS_ACME_STAGING`
- Default: `false`

### `tls.mtls_enabled`

Serve the mTLS admin listener on `server.internal_listen_addr`. Requires a server certificate.

- Env var: `KNOT_TLS_MTLS_ENABLED`
- Default: `false`

### `tls.mtls_client_ca_path`

CA bundle that admin client certificates must chain to. Absolute. Required with `mtls_enabled`.

- Env var: `KNOT_TLS_MTLS_CLIENT_CA_PATH`
- Default: unset

### `tls.mtls_admin_spki_pin`

Base64 SHA-256 SPKI pin of the admin client certificate. Required with `mtls_enabled`.

- Env var: `KNOT_TLS_MTLS_ADMIN_SPKI_PIN`
- Default: unset

## `[acl]`

### `acl.admission`

Repo creation policy. `closed`: only knot members. `open`: any account that isn't blocked.

- Env var: `KNOT_ADMISSION`
- Default: `closed`

### `acl.legacy_admin_secret_env`

Name of an env var holding a shared admin secret. When set and non-empty, the knot accepts Basic Auth as the first DID in `server.admins` on `createRecord`/`deleteRecord` for `org.tangled.knot.member` and `org.tangled.knot.block`, and serves the invite code admin method. Used by `knot-server admin`.

- Env var: `KNOT_LEGACY_ADMIN_SECRET_ENV`
- Default: unset

## `[repo]`

### `repo.scan_path`

Root directory of all repositories and the knot's meta-repo. Absolute. Must exist and be writable.

- Env var: `KNOT_SCAN_PATH`
- Default: required

### `repo.default_branch`

Default branch of new repositories.

- Env var: `KNOT_DEFAULT_BRANCH`
- Default: `main`

### `repo.contribution_policy`

Contribution policy: `anyone`, `members` or `collaborators`.

- Env var: `KNOT_CONTRIBUTION_POLICY`
- Default: `anyone`

### `repo.write_burst`

Per-account burst for authenticated writes.

- Env var: `KNOT_REPO_WRITE_BURST`
- Default: `30`

### `repo.write_refill_ms`

Refill interval of the per-account write bucket. 1 to 60000.

- Env var: `KNOT_REPO_WRITE_REFILL_MS`
- Default: `500`

## `[git]`

### `git.object_format`

Object format of new repositories: `sha256` or `sha1`.

- Env var: `KNOT_GIT_OBJECT_FORMAT`
- Default: `sha256`

## `[secrets]`

### `secrets.sealed_key_file`

Sealed key store holding the knot and per-repo signing keys. Absolute. Created if absent.

- Env var: `KNOT_SEALED_KEY_FILE`
- Default: required

### `secrets.master_key_env`

Name of the env var holding the master key that unseals `sealed_key_file`: base64, at least 32 bytes.

- Env var: `KNOT_MASTER_KEY_ENV`
- Default: required

## `[http]`

### `http.connect_timeout_ms`

Connect timeout for outbound HTTP requests.

- Env var: `KNOT_HTTP_CONNECT_TIMEOUT_MS`
- Default: `5000`

### `http.read_timeout_ms`

Read timeout for outbound HTTP requests.

- Env var: `KNOT_HTTP_READ_TIMEOUT_MS`
- Default: `30000`

### `http.request_timeout_ms`

Overall timeout for outbound HTTP requests.

- Env var: `KNOT_HTTP_REQUEST_TIMEOUT_MS`
- Default: `60000`

### `http.max_response_bytes`

Largest outbound HTTP response body read.

- Env var: `KNOT_HTTP_MAX_RESPONSE_BYTES`
- Default: `16777216`

### `http.block_private_addresses`

Use direct connections and refuse loopback, private, and other non-public
addresses for atproto, git, lfs, and handover requests. When enabled, these
clients ignore system and environment proxy settings. Turning this off does not
remove URL checks made by individual callers.

- Env var: `KNOT_HTTP_BLOCK_PRIVATE_ADDRESSES`
- Default: `true`

## `[atproto]`

### `atproto.plc_directory`

PLC directory URL. Must be `https`.

- Env var: `KNOT_PLC_DIRECTORY`
- Default: required

### `atproto.plc_sweep_width`

Num of concurrent PLC reconciliations the directory sweep runs, must be between 1 and 64.

- Env var: `KNOT_PLC_SWEEP_WIDTH`
- Default: `1`

### `atproto.repo_signing_keys`

Path to a per-repo signing key archive from `knot-migrate`. Its keys are sealed into the key store on start.

- Env var: `KNOT_REPO_SIGNING_KEYS`
- Default: unset

## `[xrpc]`

### `xrpc.max_body_bytes`

Default XRPC request body limit in bytes. `createRecord` and `putRecord` use at least the record byte limit plus room for the JSON envelope.

- Env var: `KNOT_XRPC_MAX_BODY_BYTES`
- Default: `65536`

### `xrpc.max_response_bytes`

XRPC response size limit.

- Env var: `KNOT_XRPC_MAX_RESPONSE_BYTES`
- Default: `10485760`

### `xrpc.max_archive_bytes`

Upper bound on one archive across `org.tangled.git.getArchive`, `git archive --remote` over SSH and the smart HTTP archive route.

- Env var: `KNOT_XRPC_MAX_ARCHIVE_BYTES`
- Default: `1073741824`

### `xrpc.tree_last_commit_budget_ms`

Time budget for last-commit lookup in tree listings.

- Env var: `KNOT_XRPC_TREE_LAST_COMMIT_BUDGET_MS`
- Default: `300`

### `xrpc.blob_last_commit_budget_ms`

Time budget for last-commit lookup for a blob.

- Env var: `KNOT_XRPC_BLOB_LAST_COMMIT_BUDGET_MS`
- Default: `2000`

### `xrpc.languages_budget_ms`

Time budget for language statistics.

- Env var: `KNOT_XRPC_LANGUAGES_BUDGET_MS`
- Default: `1000`

### `xrpc.max_patch_bytes`

Body limit for the `seedRepo` procedure.

- Env var: `KNOT_XRPC_MAX_PATCH_BYTES`
- Default: `16777216`

### `xrpc.max_patch_decompressed_bytes`

Limit on the total decompressed size of a patch the merge procedures parse.

- Env var: `KNOT_XRPC_MAX_PATCH_DECOMPRESSED_BYTES`
- Default: `134217728`

### `xrpc.preauth_burst`

Per-peer burst for unauthenticated requests.

- Env var: `KNOT_XRPC_PREAUTH_BURST`
- Default: `20`

### `xrpc.preauth_refill_ms`

Refill interval of the per-peer pre-auth bucket.

- Env var: `KNOT_XRPC_PREAUTH_REFILL_MS`
- Default: `100`

### `xrpc.per_peer_inflight`

Concurrent pre-auth requests per peer.

- Env var: `KNOT_XRPC_PER_PEER_INFLIGHT`
- Default: `8`

### `xrpc.global_inflight`

Concurrent pre-auth requests across all peers. Must be at least `per_peer_inflight`.

- Env var: `KNOT_XRPC_GLOBAL_INFLIGHT`
- Default: `64`

### `xrpc.max_pending_reservations`

Knot-wide limit on reserved repository keys awaiting creation.

- Env var: `KNOT_XRPC_MAX_PENDING_RESERVATIONS`
- Default: `256`

### `xrpc.per_actor_reservations`

Per-account limit on reserved repository keys awaiting creation.

- Env var: `KNOT_XRPC_PER_ACTOR_RESERVATIONS`
- Default: `32`

### `xrpc.reservation_ttl_secs`

Time a reserved repository key is held before it lapses and its sealed key is reclaimed.

- Env var: `KNOT_XRPC_RESERVATION_TTL_SECS`
- Default: `3600`

### `xrpc.fork_max_pack_bytes`

Largest pack fetched when creating a fork.

- Env var: `KNOT_XRPC_FORK_MAX_PACK_BYTES`
- Default: `1073741824`

### `xrpc.import_max_pack_bytes`

Largest pack fetched when importing a repository.

- Env var: `KNOT_XRPC_IMPORT_MAX_PACK_BYTES`
- Default: `268435456`

### `xrpc.fork_fetch_timeout_ms`

Request timeout for the fork fetch.

- Env var: `KNOT_XRPC_FORK_FETCH_TIMEOUT_MS`
- Default: `600000`

### `xrpc.trusted_proxy_header`

Header a reverse proxy appends the client address to, such as `x-forwarded-for`. Read right to left; the first entry not covered by `trusted_proxies` is the client. Unset uses the socket peer address.

- Env var: `KNOT_XRPC_TRUSTED_PROXY_HEADER`
- Default: unset

### `xrpc.trusted_proxies`

IPs or CIDR blocks whose `trusted_proxy_header` is honored. At most 32 hops are read. Empty honors the header from every peer and takes its rightmost entry. Requires `trusted_proxy_header`. Comma-separated as an env var.

- Env var: `KNOT_XRPC_TRUSTED_PROXIES`
- Default: `[]`

### `xrpc.events_replay_buffer`

Events kept for `subscribeRepos` cursor replay.

- Env var: `KNOT_XRPC_EVENTS_REPLAY_BUFFER`
- Default: `4096`

### `xrpc.events_replay_bytes`

Byte cap on the replay buffer.

- Env var: `KNOT_XRPC_EVENTS_REPLAY_BYTES`
- Default: `67108864`

### `xrpc.events_max_subscribers`

Maximum concurrent `subscribeRepos` subscribers.

- Env var: `KNOT_XRPC_EVENTS_MAX_SUBSCRIBERS`
- Default: `256`

### `xrpc.events_max_per_peer`

Maximum `subscribeRepos` subscriptions per peer.

- Env var: `KNOT_XRPC_EVENTS_MAX_PER_PEER`
- Default: `8`

### `xrpc.outbox_max_in_flight_per_spindle`

Push events the knot has in flight to one spindle at once. Each waits on the spindle syncing the push, and the default matches the spindle's default notify slots.

- Env var: `KNOT_XRPC_OUTBOX_MAX_IN_FLIGHT_PER_SPINDLE`
- Default: `64`

## `[maintenance]`

### `maintenance.enabled`

Run background git maintenance.

- Env var: `KNOT_MAINTENANCE_ENABLED`
- Default: `true`

### `maintenance.commit_graph`

Write commit-graph files.

- Env var: `KNOT_MAINTENANCE_COMMIT_GRAPH`
- Default: `true`

### `maintenance.multi_pack_index`

Write multi-pack indexes.

- Env var: `KNOT_MAINTENANCE_MULTI_PACK_INDEX`
- Default: `true`

### `maintenance.bitmap`

Write reachability bitmaps.

- Env var: `KNOT_MAINTENANCE_BITMAP`
- Default: `true`

### `maintenance.interval_secs`

Interval between maintenance passes.

- Env var: `KNOT_MAINTENANCE_INTERVAL_SECS`
- Default: `21600`

### `maintenance.repack_max_objects`

A full repack is skipped for a repository with more reachable objects than this.

- Env var: `KNOT_MAINTENANCE_REPACK_MAX_OBJECTS`
- Default: `16000000`

### `maintenance.repack_geometric_factor`

Geometric factor for pack roll-up. At least 2.

- Env var: `KNOT_MAINTENANCE_REPACK_GEOMETRIC_FACTOR`
- Default: `2`

### `maintenance.repack_loose_threshold`

A repack is due when a repository has more loose objects than this.

- Env var: `KNOT_MAINTENANCE_REPACK_LOOSE_THRESHOLD`
- Default: `6700`

### `maintenance.prune_grace_secs`

Unreachable objects younger than this are kept.

- Env var: `KNOT_MAINTENANCE_PRUNE_GRACE_SECS`
- Default: `1209600`

### `maintenance.full_repack_interval_secs`

Minimum interval between full repacks and reflog expiry of a repository.

- Env var: `KNOT_MAINTENANCE_FULL_REPACK_INTERVAL_SECS`
- Default: `432000`

### `maintenance.reflog_expire_secs`

Reflog retention.

- Env var: `KNOT_MAINTENANCE_REFLOG_EXPIRE_SECS`
- Default: `7776000`

### `maintenance.large_push_bytes`

A push pack of at least this size triggers maintenance of that repository.

- Env var: `KNOT_MAINTENANCE_LARGE_PUSH_BYTES`
- Default: `52428800`

## `[pack_cache]`

### `pack_cache.enabled`

Cache generated packs for repeated identical fetches.

- Env var: `KNOT_PACK_CACHE_ENABLED`
- Default: `true`

### `pack_cache.ttl_secs`

Lifetime of a cached pack.

- Env var: `KNOT_PACK_CACHE_TTL_SECS`
- Default: `60`

### `pack_cache.max_entry_bytes`

Largest single cached pack.

- Env var: `KNOT_PACK_CACHE_MAX_ENTRY_BYTES`
- Default: `67108864`

### `pack_cache.max_total_bytes`

Total pack cache size, clamped to a share of the memory budget.

- Env var: `KNOT_PACK_CACHE_MAX_TOTAL_BYTES`
- Default: `2147483648`

## `[pack]`

### `pack.max_objects`

Most objects in one generated pack.

- Env var: `KNOT_PACK_MAX_OBJECTS`
- Default: `16000000`

### `pack.max_total_bytes`

Largest generated pack.

- Env var: `KNOT_PACK_MAX_TOTAL_BYTES`
- Default: `68719476736`

### `pack.selection_max_objects`

Most objects walked when selecting objects to send.

- Env var: `KNOT_PACK_SELECTION_MAX_OBJECTS`
- Default: `16000000`

### `pack.selection_time_budget_secs`

Time budget for object selection.

- Env var: `KNOT_PACK_SELECTION_TIME_BUDGET_SECS`
- Default: `600`

## `[lfs]`

### `lfs.store_path`

LFS objects and atproto record attachments; must be absolute path, must exist + be writable, must be outside the `repo.scan_path`.

- Env var: `KNOT_LFS_STORE_PATH`
- Default: required

### `lfs.max_object_bytes`

Largest LFS object.

- Env var: `KNOT_LFS_MAX_OBJECT_BYTES`
- Default: `5368709120`

### `lfs.free_space_floor_bytes`

Uploads are refused when free disk space is below this.

- Env var: `KNOT_LFS_FREE_SPACE_FLOOR_BYTES`
- Default: `1073741824`

### `lfs.gc_grace_secs`

Unreferenced LFS objects younger than this are kept.

- Env var: `KNOT_LFS_GC_GRACE_SECS`
- Default: `1209600`

### `lfs.gc_interval_secs`

Interval between LFS garbage collection passes.

- Env var: `KNOT_LFS_GC_INTERVAL_SECS`
- Default: `21600`

### `lfs.max_ssh_transfers`

Concurrent LFS transfers over SSH.

- Env var: `KNOT_LFS_MAX_SSH_TRANSFERS`
- Default: `16`

### `lfs.max_http_downloads`

Concurrent LFS downloads over HTTP.

- Env var: `KNOT_LFS_MAX_HTTP_DOWNLOADS`
- Default: `64`

## `[social]`

### `social.repo_budget_bytes`

Byte budget over the live record versions of one repository, across all collections. A write past the budget gets `429`.

- Env var: `KNOT_SOCIAL_REPO_BUDGET_BYTES`
- Default: `1073741824`

### `social.foster_url`

Foster knot the knot pulls shadowed social records from at boot, for the one-time 2026-10-28 upgrade. Empty disables the pull.

- Env var: `KNOT_SOCIAL_FOSTER_URL`
- Default: `https://knot2.mock.tangled.org`

### `social.foster_boot_width`

Num of concurrent handovers the boot-time foster pull will do, must be between 1 and 256.

- Env var: `KNOT_SOCIAL_FOSTER_BOOT_WIDTH`
- Default: `4`

## `[keyfill]`

### `keyfill.key_budget_mib`

Memory budget for cached SSH keys, in MiB. 1 to 1048576.

- Env var: `KNOT_KEYFILL_KEY_BUDGET_MIB`
- Default: `64`

### `keyfill.ttl_secs`

Time a fetched SSH key set stays valid.

- Env var: `KNOT_KEYFILL_TTL_SECS`
- Default: `3600`

### `keyfill.reprieve_retry_secs`

Retry interval while a key refresh fails.

- Env var: `KNOT_KEYFILL_REPRIEVE_RETRY_SECS`
- Default: `300`

### `keyfill.reprieve_budget_secs`

Time cached keys stay usable while refresh fails. Must be at least `reprieve_retry_secs`.

- Env var: `KNOT_KEYFILL_REPRIEVE_BUDGET_SECS`
- Default: `21600`

## `[leases]`

### `leases.ttl_days`

Default read lease lifetime for private-repository indexers that omit `ttl`, in days. Must be between `min_days` and `max_days`.

- Env var: `KNOT_LEASES_TTL_DAYS`
- Default: `3`

### `leases.min_days`

Minimum read lease lifetime an indexer entry or `ttl_days` may set, in days. 1 to 365.

- Env var: `KNOT_LEASES_MIN_DAYS`
- Default: `1`

### `leases.max_days`

Maximum read lease lifetime an indexer entry or `ttl_days` may set, in days. 1 to 365.

- Env var: `KNOT_LEASES_MAX_DAYS`
- Default: `30`

## `[migrate]`

### `migrate.width`

Num of concurrent repos the startup migration to the v1.21 record chain converts, must be between 1 and 256.

- Env var: `KNOT_MIGRATE_WIDTH`
- Default: `4`

## `[resources]`

### `resources.max_threads`

Worker thread cap. `0` uses the available parallelism.

- Env var: `KNOT_MAX_THREADS`
- Default: `0`

### `resources.max_memory_bytes`

Memory budget. `0` derives it from the cgroup limit or available memory.

- Env var: `KNOT_MAX_MEMORY_BYTES`
- Default: `0`

## `[homepage]`

### `homepage.enabled`

Serve an HTML homepage at `/`.

- Env var: `KNOT_HOMEPAGE_ENABLED`
- Default: `true`

### `homepage.path`

HTML file served as the homepage. Absolute. Unset serves the built-in page.

- Env var: `KNOT_HOMEPAGE_PATH`
- Default: unset

## `[links]`

### `links.privacy_policy`

Privacy policy URL, served by `org.tangled.knot.describeKnot`.

- Env var: `KNOT_LINKS_PRIVACY_POLICY`
- Default: unset

### `links.terms_of_service`

Terms of service URL, served by `org.tangled.knot.describeKnot`.

- Env var: `KNOT_LINKS_TERMS_OF_SERVICE`
- Default: unset

## `[contact]`

### `contact.email`

Operator contact email, served by `org.tangled.knot.describeKnot`.

- Env var: `KNOT_CONTACT_EMAIL`
- Default: required

## `[sync]`

### `sync.indexers`

Default indexer list every new private repository starts with. Each entry has a unique `did`, a non-empty `lxm` list of read methods it may call, and an optional lease `ttl` in seconds between `leases.min_days` and `leases.max_days`, for example `{ did = "did:web:bobbin.example", lxm = ["com.atproto.sync.getRepo"], ttl = 604800 }`. The repository owner edits the list afterwards. JSON as an env var.

- Env var: `KNOT_SYNC_INDEXERS`
- Default: `[]`

## `[messages.*]`

Text the knot sends to git clients. Placeholders in braces are filled in at runtime. Multi-line keys take a list of lines or one newline-separated string.

### `[messages.push]`

#### `messages.push.ack`

Multi-line. Placeholders: `{knot}`, `{refs}`.

- Env var: `KNOT_MESSAGES_PUSH_ACK`
- Default: `["{knot} received {refs}."]`

#### `messages.push.pull_request`

Multi-line. Placeholders: `{url}`.

- Env var: `KNOT_MESSAGES_PUSH_PULL_REQUEST`
- Default: `["", "-> Open pull request for this branch:", " {url}", ""]`

### `[messages.fetch]`

#### `messages.fetch.motd`

Multi-line. Placeholders: `{knot}`.

- Env var: `KNOT_MESSAGES_FETCH_MOTD`
- Default: `["Thanks for using {knot}!"]`

#### `messages.fetch.enumerating`

Multi-line. Placeholders: `{count}`.

- Env var: `KNOT_MESSAGES_FETCH_ENUMERATING`
- Default: `["Enumerating objects: {count}, done."]`

#### `messages.fetch.total`

Multi-line. Placeholders: `{count}`.

- Env var: `KNOT_MESSAGES_FETCH_TOTAL`
- Default: `["Total {count}, done."]`

#### `messages.fetch.fatal`

Placeholders: `{error}`.

- Env var: `KNOT_MESSAGES_FETCH_FATAL`
- Default: `knot: {error}`

### `[messages.reject]`

#### `messages.reject.reserved_refs`

Placeholders: none.

- Env var: `KNOT_MESSAGES_REJECT_RESERVED_REFS`
- Default: `refs/cobs/*, refs/cob-checkpoints/*, refs/hidden/*, refs/atproto/* and refs/tngl/* are reserved and can't be pushed`

#### `messages.reject.cob_delete`

Placeholders: none.

- Env var: `KNOT_MESSAGES_REJECT_COB_DELETE`
- Default: `refs/cobs/* stores append-only collaborative objects and cannot be deleted`

#### `messages.reject.cob_retired`

Placeholders: none.

- Env var: `KNOT_MESSAGES_REJECT_COB_RETIRED`
- Default: `refs/cobs/* no longer takes new collaborative objects`

#### `messages.reject.hidden_reserved`

Placeholders: none.

- Env var: `KNOT_MESSAGES_REJECT_HIDDEN_RESERVED`
- Default: `refs/hidden/* is reserved and can't be pushed`

#### `messages.reject.atproto_reserved`

Placeholders: none.

- Env var: `KNOT_MESSAGES_REJECT_ATPROTO_RESERVED`
- Default: `refs/atproto/* is reserved for the knot's atproto commit chain and can't be pushed`

#### `messages.reject.tngl_reserved`

Placeholders: none.

- Env var: `KNOT_MESSAGES_REJECT_TNGL_RESERVED`
- Default: `refs/tngl/* is reserved for knot-written keep refs and can't be pushed`

#### `messages.reject.checkpoint_reserved`

Placeholders: none.

- Env var: `KNOT_MESSAGES_REJECT_CHECKPOINT_RESERVED`
- Default: `refs/cob-checkpoints/* is reserved for knot-written collaborative-object snapshots and can't be pushed`

#### `messages.reject.cob_verification`

Placeholders: `{error}`.

- Env var: `KNOT_MESSAGES_REJECT_COB_VERIFICATION`
- Default: `collaborative-object verification failed: {error}`

#### `messages.reject.ref_exists`

Placeholders: none.

- Env var: `KNOT_MESSAGES_REJECT_REF_EXISTS`
- Default: `reference already exists`

#### `messages.reject.stale_old_value`

Placeholders: none.

- Env var: `KNOT_MESSAGES_REJECT_STALE_OLD_VALUE`
- Default: `stale info: old value doesn't match`

#### `messages.reject.missing_objects`

Placeholders: none.

- Env var: `KNOT_MESSAGES_REJECT_MISSING_OBJECTS`
- Default: `missing necessary objects`

#### `messages.reject.missing_objects_for`

Placeholders: `{ref}`.

- Env var: `KNOT_MESSAGES_REJECT_MISSING_OBJECTS_FOR`
- Default: `missing necessary objects for {ref}`

#### `messages.reject.atomic_failed`

Placeholders: none.

- Env var: `KNOT_MESSAGES_REJECT_ATOMIC_FAILED`
- Default: `atomic transaction failed`

#### `messages.reject.atomic_aborted`

Placeholders: none.

- Env var: `KNOT_MESSAGES_REJECT_ATOMIC_ABORTED`
- Default: `atomic push aborted`

#### `messages.reject.authorization_unavailable`

Placeholders: none.

- Env var: `KNOT_MESSAGES_REJECT_AUTHORIZATION_UNAVAILABLE`
- Default: `authorization unavailable`

#### `messages.reject.unpacker_error`

Placeholders: none.

- Env var: `KNOT_MESSAGES_REJECT_UNPACKER_ERROR`
- Default: `unpacker error`

#### `messages.reject.ref_snapshot_unavailable`

Placeholders: none.

- Env var: `KNOT_MESSAGES_REJECT_REF_SNAPSHOT_UNAVAILABLE`
- Default: `ref snapshot unavailable`

#### `messages.reject.object_migration_failed`

Placeholders: none.

- Env var: `KNOT_MESSAGES_REJECT_OBJECT_MIGRATION_FAILED`
- Default: `object migration failed`

### `[messages.ssh]`

#### `messages.ssh.greeting`

Multi-line. Placeholders: `{user}`, `{knot}`.

- Env var: `KNOT_MESSAGES_SSH_GREETING`
- Default: `["Hi {user}! You're authenticated to {knot} knot.", "This knot serves git over ssh, so there's no shell here. :P", "Clone repo with: git clone {knot}:<repoDID>"]`

#### `messages.ssh.greeting_unknown`

Multi-line. Placeholders: `{knot}`.

- Env var: `KNOT_MESSAGES_SSH_GREETING_UNKNOWN`
- Default: `["Hi there! This is the {knot} knot.", "This knot serves git over ssh, so there's no shell here. :P", "Clone repo with: git clone {knot}:<repoDID>", "Publish your ssh key to your atproto account so this knot can identify your pushes.", "Put your handle in the url, as in yourhandle@{knot}:<repoDID>, so your ssh client can find your registered key on its own."]`

#### `messages.ssh.unsupported_command`

Placeholders: none.

- Env var: `KNOT_MESSAGES_SSH_UNSUPPORTED_COMMAND`
- Default: `knot: unsupported command`

#### `messages.ssh.too_many_operations`

Placeholders: none.

- Env var: `KNOT_MESSAGES_SSH_TOO_MANY_OPERATIONS`
- Default: `knot: too many concurrent operations from your address, try again shortly`

#### `messages.ssh.repo_not_found`

Placeholders: none.

- Env var: `KNOT_MESSAGES_SSH_REPO_NOT_FOUND`
- Default: `knot: repository not found`

#### `messages.ssh.index_warming`

Placeholders: none.

- Env var: `KNOT_MESSAGES_SSH_INDEX_WARMING`
- Default: `knot: repository index is warming, retry shortly`

#### `messages.ssh.key_not_registered`

Placeholders: `{authorized}`.

- Env var: `KNOT_MESSAGES_SSH_KEY_NOT_REGISTERED`
- Default: `knot: this ssh key doesn't match any key published by the accounts that may push here. Authorized: {authorized}. If your agent offers several keys, add -o IdentitiesOnly=yes so it offers your registered key.`

#### `messages.ssh.identity_unavailable`

Placeholders: none.

- Env var: `KNOT_MESSAGES_SSH_IDENTITY_UNAVAILABLE`
- Default: `knot: couldn't read the account records needed to check your ssh key, retry shortly`

#### `messages.ssh.push_denied`

Placeholders: none.

- Env var: `KNOT_MESSAGES_SSH_PUSH_DENIED`
- Default: `knot: you aren't authorized to push to this repository.`

#### `messages.ssh.shutting_down`

Placeholders: none.

- Env var: `KNOT_MESSAGES_SSH_SHUTTING_DOWN`
- Default: `knot: server is shutting down`

#### `messages.ssh.archive_malformed`

Placeholders: none.

- Env var: `KNOT_MESSAGES_SSH_ARCHIVE_MALFORMED`
- Default: `knot: malformed upload-archive request`

#### `messages.ssh.archive_timeout`

Placeholders: none.

- Env var: `KNOT_MESSAGES_SSH_ARCHIVE_TIMEOUT`
- Default: `knot: upload-archive request timed out`

#### `messages.ssh.archive_failed`

Placeholders: none.

- Env var: `KNOT_MESSAGES_SSH_ARCHIVE_FAILED`
- Default: `knot: upload-archive failed`

#### `messages.ssh.advertise_failed`

Placeholders: none.

- Env var: `KNOT_MESSAGES_SSH_ADVERTISE_FAILED`
- Default: `knot: cannot advertise refs`

#### `messages.ssh.push_too_large`

Placeholders: none.

- Env var: `KNOT_MESSAGES_SSH_PUSH_TOO_LARGE`
- Default: `knot: push exceeds configured size limit`

#### `messages.ssh.receive_deadline`

Placeholders: none.

- Env var: `KNOT_MESSAGES_SSH_RECEIVE_DEADLINE`
- Default: `knot: receive exceeded its time budget`

#### `messages.ssh.malformed_pack`

Placeholders: none.

- Env var: `KNOT_MESSAGES_SSH_MALFORMED_PACK`
- Default: `knot: malformed pack stream`

#### `messages.ssh.receive_read_error`

Placeholders: none.

- Env var: `KNOT_MESSAGES_SSH_RECEIVE_READ_ERROR`
- Default: `knot: receive read error`

#### `messages.ssh.receive_ended_early`

Placeholders: none.

- Env var: `KNOT_MESSAGES_SSH_RECEIVE_ENDED_EARLY`
- Default: `knot: receive stream ended early`

#### `messages.ssh.receive_failed`

Placeholders: none.

- Env var: `KNOT_MESSAGES_SSH_RECEIVE_FAILED`
- Default: `knot: receive-pack failed`

### `[messages.http]`

#### `messages.http.push_denied`

Placeholders: none.

- Env var: `KNOT_MESSAGES_HTTP_PUSH_DENIED`
- Default: `you aren't authorized to push to this repository`

#### `messages.http.repo_not_found`

Placeholders: none.

- Env var: `KNOT_MESSAGES_HTTP_REPO_NOT_FOUND`
- Default: `repository not found`

#### `messages.http.push_too_large`

Placeholders: none.

- Env var: `KNOT_MESSAGES_HTTP_PUSH_TOO_LARGE`
- Default: `push exceeds the configured size limit`

#### `messages.http.malformed_pack`

Placeholders: `{error}`.

- Env var: `KNOT_MESSAGES_HTTP_MALFORMED_PACK`
- Default: `malformed pack stream: {error}`

#### `messages.http.receive_ended_early`

Placeholders: none.

- Env var: `KNOT_MESSAGES_HTTP_RECEIVE_ENDED_EARLY`
- Default: `receive stream ended early`

### `[messages.lfs]`

#### `messages.lfs.invalid_oid`

Placeholders: `{value}`.

- Env var: `KNOT_MESSAGES_LFS_INVALID_OID`
- Default: `invalid LFS oid {value}`

#### `messages.lfs.hash_mismatch`

Placeholders: `{declared}`, `{computed}`.

- Env var: `KNOT_MESSAGES_LFS_HASH_MISMATCH`
- Default: `oid mismatch, declared {declared}, computed {computed}`

#### `messages.lfs.size_mismatch`

Placeholders: `{declared}`, `{received}`.

- Env var: `KNOT_MESSAGES_LFS_SIZE_MISMATCH`
- Default: `size mismatch, declared {declared}, received {received}`

#### `messages.lfs.size_limit_exceeded`

Placeholders: `{declared}`, `{limit}`.

- Env var: `KNOT_MESSAGES_LFS_SIZE_LIMIT_EXCEEDED`
- Default: `object size {declared} exceeds limit {limit}`

#### `messages.lfs.free_space_denied`

Placeholders: `{free}`, `{floor}`.

- Env var: `KNOT_MESSAGES_LFS_FREE_SPACE_DENIED`
- Default: `free space {free} below floor {floor}`

#### `messages.lfs.not_found`

Placeholders: `{oid}`.

- Env var: `KNOT_MESSAGES_LFS_NOT_FOUND`
- Default: `object {oid} not found`

#### `messages.lfs.framing`

Placeholders: `{detail}`.

- Env var: `KNOT_MESSAGES_LFS_FRAMING`
- Default: `protocol framing fault: {detail}`

#### `messages.lfs.too_many`

Placeholders: `{what}`, `{limit}`.

- Env var: `KNOT_MESSAGES_LFS_TOO_MANY`
- Default: `too many {what} in one message, limit {limit}`

#### `messages.lfs.unknown_command`

Placeholders: `{command}`.

- Env var: `KNOT_MESSAGES_LFS_UNKNOWN_COMMAND`
- Default: `unknown command {command}`

#### `messages.lfs.unsupported_version`

Placeholders: `{version}`.

- Env var: `KNOT_MESSAGES_LFS_UNSUPPORTED_VERSION`
- Default: `unsupported version {version}`

#### `messages.lfs.unsupported_hash`

Placeholders: `{algorithm}`.

- Env var: `KNOT_MESSAGES_LFS_UNSUPPORTED_HASH`
- Default: `unsupported hash algorithm {algorithm}`

#### `messages.lfs.put_on_download`

Placeholders: none.

- Env var: `KNOT_MESSAGES_LFS_PUT_ON_DOWNLOAD`
- Default: `put-object isn't allowed on a download channel`

#### `messages.lfs.verify_on_download`

Placeholders: none.

- Env var: `KNOT_MESSAGES_LFS_VERIFY_ON_DOWNLOAD`
- Default: `verify-object isn't allowed on a download channel`

#### `messages.lfs.get_on_upload`

Placeholders: none.

- Env var: `KNOT_MESSAGES_LFS_GET_ON_UPLOAD`
- Default: `get-object isn't allowed on an upload channel`

#### `messages.lfs.put_no_body`

Placeholders: none.

- Env var: `KNOT_MESSAGES_LFS_PUT_NO_BODY`
- Default: `put-object is missing its object body`

## NixOS module

`services.tangled.knot-rs` renders `settings` to `/etc/knot/config.toml`, checks it with `knot-server validate --config-only` at build time when the build platform can run the binary, and runs `knot-server --config /etc/knot/config.toml`. Keys under `settings` not listed below pass through unchanged.

### `services.tangled.knot-rs.enable`

Enable the knot service.

- Default: `false`

### `services.tangled.knot-rs.package`

Package providing `knot-server`.

- Default: none

### `services.tangled.knot-rs.user`

User the knot runs as and owner of the repositories.

- Default: `"knot"`

### `services.tangled.knot-rs.group`

Group the knot runs as.

- Default: value of `user`

### `services.tangled.knot-rs.stateDir`

State directory; base for the path defaults below.

- Default: `"/var/lib/knot"`

### `services.tangled.knot-rs.openFirewall`

Open the TCP port of each non-loopback listen address, and the UDP port for HTTP/3 when TLS is on.

- Default: `true`

### `services.tangled.knot-rs.environmentFile`

systemd `EnvironmentFile`. Must be set; holds the master key. Its `KNOT_*` variables override `settings`.

- Default: `null`

### `services.tangled.knot-rs.settings.server.hostname`

`server.hostname`.

- Default: none

### `services.tangled.knot-rs.settings.server.admins`

`server.admins`. Non-empty list.

- Default: none

### `services.tangled.knot-rs.settings.server.listen_addr`

`server.listen_addr`.

- Default: `"127.0.0.1:5555"`

### `services.tangled.knot-rs.settings.server.internal_listen_addr`

`server.internal_listen_addr`.

- Default: `"[::1]:5444"`

### `services.tangled.knot-rs.settings.server.ssh_listen_addr`

`server.ssh_listen_addr`. Must not be a port `services.openssh` listens on.

- Default: `"[::]:2222"`

### `services.tangled.knot-rs.settings.server.ssh_host_key_file`

`server.ssh_host_key_file`.

- Default: `"${stateDir}/ssh_host_key"`

### `services.tangled.knot-rs.settings.acl.admission`

`acl.admission`: `closed` or `open`.

- Default: `"closed"`

### `services.tangled.knot-rs.settings.repo.scan_path`

`repo.scan_path`.

- Default: `"${stateDir}/repos"`

### `services.tangled.knot-rs.settings.git.object_format`

`git.object_format`: `sha1` or `sha256`.

- Default: `"sha256"`

### `services.tangled.knot-rs.settings.secrets.sealed_key_file`

`secrets.sealed_key_file`.

- Default: `"${stateDir}/sealed-keys"`

### `services.tangled.knot-rs.settings.secrets.master_key_env`

`secrets.master_key_env`.

- Default: `"KNOT_MASTER_KEY"`

### `services.tangled.knot-rs.settings.atproto.plc_directory`

`atproto.plc_directory`.

- Default: none

### `services.tangled.knot-rs.settings.contact.email`

`contact.email`.

- Default: none

### `services.tangled.knot-rs.settings.xrpc.trusted_proxy_header`

`xrpc.trusted_proxy_header`.

- Default: `null`

### `services.tangled.knot-rs.settings.lfs.store_path`

`lfs.store_path`.

- Default: none

### `services.tangled.knot-rs.settings.tls.cert_path`

`tls.cert_path`.

- Default: `null`

### `services.tangled.knot-rs.settings.tls.key_path`

`tls.key_path`.

- Default: `null`

### `services.tangled.knot-rs.settings.tls.http3`

`tls.http3`.

- Default: `true`

### `services.tangled.knot-rs.settings.tls.acme_enabled`

`tls.acme_enabled`. Requires a non-loopback `listen_addr`.

- Default: `false`

### `services.tangled.knot-rs.settings.tls.acme_cache_dir`

`tls.acme_cache_dir`.

- Default: `"${stateDir}/acme"`

### `services.tangled.knot-rs.settings.tls.acme_contact`

`tls.acme_contact`.

- Default: `null`

### `services.tangled.knot-rs.settings.tls.acme_staging`

`tls.acme_staging`.

- Default: `false`

### `services.tangled.knot-rs.settings.tls.mtls_enabled`

`tls.mtls_enabled`.

- Default: `false`

### `services.tangled.knot-rs.settings.tls.mtls_client_ca_path`

`tls.mtls_client_ca_path`.

- Default: `null`

### `services.tangled.knot-rs.settings.tls.mtls_admin_spki_pin`

`tls.mtls_admin_spki_pin`.

- Default: `null`
