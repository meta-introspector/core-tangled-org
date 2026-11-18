---
title: Spindle configuration
description: Every environment variable read by spindle and cilogs, with its default.
---

Spindle is configured by environment variables only. Durations use Go
syntax (`5m`, `720h`) and lists are comma-separated.

## Role

### `SPINDLE_ROLE`

`standalone` ingests events and runs jobs, `mill` ingests events and places jobs on executors, `executor` dials a mill and runs jobs.

- Default: `standalone`

### `SPINDLE_LOG_FORMAT`

Format of logs on stderr: `text` or `json`.

- Default: `text`

## Server

### `SPINDLE_SERVER_HOSTNAME`

Public hostname. The spindle DID is `did:web:<hostname>`.

- Default: required

### `SPINDLE_SERVER_OWNER`

DID of the spindle owner, always an admin.

- Default: required in standalone and mill

### `SPINDLE_SERVER_ADMINS`

DIDs of additional admins. Each entry must be a valid DID.

- Default: unset

### `SPINDLE_SERVER_ADMISSION`

`closed` serves admins and the allow-list, `open` serves anyone who is not banned.

- Default: `closed`

### `SPINDLE_SERVER_KEY_PATH`

PEM file with the EC P-256 private key behind `/.well-known/did.json`.

- Default: required in standalone and mill

### `SPINDLE_SERVER_LISTEN_ADDR`

HTTP listen address.

- Default: `0.0.0.0:6555`

### `SPINDLE_SERVER_METRICS_LISTEN_ADDR`

Prometheus metrics listen address.

- Default: `127.0.0.1:9091`

### `SPINDLE_SERVER_DB_PATH`

SQLite database path. Also the default `--db` of the admin subcommands.

- Default: `spindle.db`

### `SPINDLE_SERVER_REPO_DIR`

Directory of per-repo checkouts.

- Default: `repos`

### `SPINDLE_SERVER_JETSTREAM_ENDPOINT`

Jetstream endpoint for live events.

- Default: `wss://jetstream1.us-west.bsky.network/subscribe`

### `SPINDLE_SERVER_PLC_URL`

PLC directory for DID resolution.

- Default: `https://plc.directory`

### `SPINDLE_SERVER_DEV`

Development mode: allows plain HTTP and private-network addresses for knots, webhooks, clones and backfill.

- Default: `false`

### `SPINDLE_SERVER_DEV_EXTRA_HOSTS`

Hostnames mapped to `host-gateway` in nixery workflow containers.

- Default: unset

### `SPINDLE_SERVER_LOG_DIR`

Directory of workflow log files. In standalone, the disk artifact store when `SPINDLE_ARTIFACT_STORES_DISK_DIR` is unset.

- Default: `/var/log/spindle`

### `SPINDLE_SERVER_LOG_MAX_BYTES`

Maximum size of one workflow's stored log, in bytes. Output past it is dropped. `0` means no cap.

- Default: `33554432`

### `SPINDLE_SERVER_MAX_JOB_COUNT`

Pipelines that run at once, not counting those whose workflows all run on Namespace.

- Default: `2`

### `SPINDLE_SERVER_REPO_JOB_WORKERS`

Repos refreshed at once, shared between knots. Must be greater than zero.

- Default: `256`

### `SPINDLE_SERVER_NOTIFY_SLOTS`

Knot notify events processed at once, shared between knots. Must be greater than zero.

- Default: `64`

### `SPINDLE_SERVER_PRIORITY_KNOTS`

Knot hosts or `did:web` DIDs that get reserved repo job workers and notify slots.

- Default: unset

### `SPINDLE_SERVER_PRIORITY_REPO_JOB_WORKERS`

Repo job workers reserved for priority knots. `0` means a quarter of `SPINDLE_SERVER_REPO_JOB_WORKERS`.

- Default: `0`

### `SPINDLE_SERVER_PRIORITY_NOTIFY_SLOTS`

Notify slots reserved for priority knots. `0` means a quarter of `SPINDLE_SERVER_NOTIFY_SLOTS`.

- Default: `0`

### `SPINDLE_SERVER_DOCKER_SOCKET`

Docker socket mounted into nixery workflow containers and set as their `DOCKER_HOST`. Gives authors root on the host.

- Default: unset

### `SPINDLE_SERVER_CORS_ORIGINS`

Origins allowed to call XRPC from a browser. Set it empty to disable CORS.

- Default: `*`

### `SPINDLE_SERVER_LOGS_ADDR`

`host:port` of a cilogs SSH server, returned to a knot whose push scheduled a pipeline.

- Default: unset

## Contact and links

Served by `org.tangled.spindle.describeSpindle`.

### `SPINDLE_CONTACT_EMAIL`

Operator contact email.

- Default: required in standalone and mill

### `SPINDLE_LINKS_PRIVACY_POLICY`

Privacy policy URL. Absolute.

- Default: unset

### `SPINDLE_LINKS_TERMS_OF_SERVICE`

Terms of service URL. Absolute.

- Default: unset

## Backfill

### `SPINDLE_SERVER_HYDRANT_DIR`

Directory of the embedded hydrant database, its API socket and the spindle cursor.

- Default: `hydrant`

## Secrets

### `SPINDLE_SERVER_SECRETS_PROVIDER`

`sqlite` stores secrets in the spindle database, `openbao` uses an OpenBao Proxy.

- Default: `sqlite`

### `SPINDLE_SERVER_SECRETS_OPENBAO_PROXY_ADDR`

OpenBao Proxy address.

- Default: `http://127.0.0.1:8200`

### `SPINDLE_SERVER_SECRETS_OPENBAO_MOUNT`

KV v2 mount.

- Default: `spindle`

## Nixery engine

### `SPINDLE_NIXERY_PIPELINES_NIXERY`

Nixery host that builds workflow images.

- Default: `nixery.tangled.sh`

### `SPINDLE_NIXERY_PIPELINES_WORKFLOW_TIMEOUT`

Default workflow timeout.

- Default: `5m`

### `SPINDLE_NIXERY_PIPELINES_MAX_JOB_MEMORY_MB`

Memory limit per workflow container, in MiB.

- Default: `6144`

### `SPINDLE_NIXERY_PIPELINES_MAX_CONCURRENT_WORKFLOWS`

Workflow containers running at once.

- Default: `8`

## MicroVM engine

### `SPINDLE_MICROVM_PIPELINES_IMAGE_DIR`

Directory of microVM images. Required by microVM workflows.

- Default: unset

### `SPINDLE_MICROVM_PIPELINES_OVERLAY_DIR`

Directory of per-workflow temporary disks.

- Default: system temp dir

### `SPINDLE_MICROVM_PIPELINES_DEFAULT_IMAGE`

Image used when a workflow sets no `image`.

- Default: `nixos-x86_64`

### `SPINDLE_MICROVM_PIPELINES_AGENT_PORT`

vsock port of the guest agent.

- Default: `10240`

### `SPINDLE_MICROVM_PIPELINES_ENABLE_KVM`

Use KVM acceleration.

- Default: `true`

### `SPINDLE_MICROVM_PIPELINES_WORKFLOW_TIMEOUT`

Default workflow timeout.

- Default: `5m`

### `SPINDLE_MICROVM_PIPELINES_AGING_THRESHOLD`

Queue time after which smaller requests can no longer go ahead of a workflow.

- Default: `30s`

### `SPINDLE_MICROVM_PIPELINES_MAX_TOTAL_MEMORY_MIB`

Memory across all running microVMs, in MiB. `0` means unlimited.

- Default: `0`

### `SPINDLE_MICROVM_PIPELINES_MAX_TOTAL_VCPUS`

vCPUs across all running microVMs. `0` means unlimited.

- Default: `0`

### `SPINDLE_MICROVM_PIPELINES_MAX_TOTAL_DISK_MIB`

Disk across all running microVMs, in MiB. `0` means unlimited.

- Default: `0`

### `SPINDLE_MICROVM_PIPELINES_MAX_WORKFLOW_MEMORY_MIB`

Memory one workflow may request, in MiB. `0` means unlimited.

- Default: `0`

### `SPINDLE_MICROVM_PIPELINES_MAX_WORKFLOW_VCPUS`

vCPUs one workflow may request. `0` means unlimited.

- Default: `0`

### `SPINDLE_MICROVM_PIPELINES_MAX_WORKFLOW_DISK_MIB`

Disk one workflow may request, in MiB. `0` means unlimited.

- Default: `0`

### Cgroups

#### `SPINDLE_MICROVM_PIPELINES_ENABLE_CGROUPS`

Run each workflow's processes in a per-workflow cgroup.

- Default: `false`

#### `SPINDLE_MICROVM_PIPELINES_CGROUP_PARENT`

Parent cgroup. `self` is the spindle process's own cgroup.

- Default: `self`

#### `SPINDLE_MICROVM_PIPELINES_CGROUP_PIDS_MAX`

Process limit per workflow cgroup.

- Default: `4096`

#### `SPINDLE_MICROVM_PIPELINES_CGROUP_SWAP_MAX_MIB`

Swap limit per workflow cgroup, in MiB.

- Default: unset

#### `SPINDLE_MICROVM_PIPELINES_CGROUP_CPU_MAX_PERCENT`

CPU quota as a percentage of one core. `0` caps each VM at its vCPU count, negative disables the limit.

- Default: `0`

#### `SPINDLE_MICROVM_PIPELINES_CGROUP_IO_WEIGHT`

IO weight, 1 to 10000. `0` leaves IO unlimited.

- Default: `0`

#### `SPINDLE_MICROVM_PIPELINES_CGROUP_SUPERVISOR_MEMORY_MIN_MIB`

`memory.min` of the spindle supervisor cgroup, in MiB.

- Default: `512`

### Debug SSH

#### `SPINDLE_MICROVM_PIPELINES_DEBUG_SSH_ENABLED`

Allow SSH into the VM of a failed workflow.

- Default: `false`

#### `SPINDLE_MICROVM_PIPELINES_DEBUG_SSH_LISTEN_ADDR`

Debug SSH listen address.

- Default: `0.0.0.0:2222`

#### `SPINDLE_MICROVM_PIPELINES_DEBUG_SSH_HOST`

Host in the printed SSH command.

- Default: unset

#### `SPINDLE_MICROVM_PIPELINES_DEBUG_SSH_JUMP_HOST`

Jump host in the printed SSH command.

- Default: unset

#### `SPINDLE_MICROVM_PIPELINES_DEBUG_SSH_HOST_KEY_PATH`

Host private key. Unset generates one next to the database.

- Default: unset

#### `SPINDLE_MICROVM_PIPELINES_DEBUG_SSH_GRACE_PERIOD`

Time a failed workflow's VM stays up after failure.

- Default: `5m`

## Namespace engine

Runs workflows in the repo owner's own [Namespace](https://namespace.so)
workspace. The spindle stores no Namespace credential: each run signs in
with its [OIDC](#oidc) token, so `SPINDLE_OIDC_ISSUER` is required.

The spindle doesn't limit how many Namespace workflows run at once. When the
workspace is full, a run waits in its "Start a Namespace instance" step until
an instance ends. Pipelines whose workflows all use Namespace don't count
towards `SPINDLE_SERVER_MAX_JOB_COUNT`. The spindle refuses to start with a
`SPINDLE_NAMESPACE_PIPELINES_` variable not listed below, such as
`MAX_CONCURRENT_WORKFLOWS`, rather than ignore it.

### `SPINDLE_NAMESPACE_PIPELINES_ENABLED`

Offer `engine: namespace`.

- Default: `false`

### `SPINDLE_NAMESPACE_PIPELINES_WORKFLOW_TIMEOUT`

Default workflow timeout, at most `6h`.

- Default: `30m`

### `SPINDLE_NAMESPACE_PIPELINES_DEFAULT_MACHINE`

Machine for workflows that set no `namespace.machine`.

- Default: `linux/amd64:2x4`

### `SPINDLE_NAMESPACE_PIPELINES_DEFAULT_IMAGE`

Image for Linux workflows that set no `image`. Needs `bash` and `git`, and `nix` for `dependencies`.

- Default: `docker.io/nixos/nix:latest`

### `SPINDLE_NAMESPACE_PIPELINES_COMPUTE_ENDPOINT`

Namespace compute API.

- Default: `https://us.compute.namespaceapis.com`

### `SPINDLE_NAMESPACE_PIPELINES_IAM_ENDPOINT`

Where a run's OIDC token is exchanged for a workspace token.

- Default: `https://iam.namespaceapis.com`

## Nix cache

### `SPINDLE_NIX_CACHE_READ_URLS`

Binary caches microVM guests read from (http or https). Replaces cache.nixos.org, so list it too or guests build all from source.

- Default: unset

### `SPINDLE_NIX_CACHE_TRUSTED_PUBLIC_KEYS`

Trusted public keys for those caches.

- Default: unset

### `SPINDLE_NIX_CACHE_UPLOAD_URL`

Shared binary cache that guest builds are uploaded to. Safe only with trusted owners; see [Self-hosting](/docs/spindles/self-hosting/#caches).

- Default: unset

### `SPINDLE_NIX_CACHE_SHARE_PRIVATE_BUILDS`

Upload private repositories' builds to the upload URL too. Every repository reads that cache, so they can all read those builds.

- Default: `false`

### `SPINDLE_NIX_CACHE_REQUIRE_SIGNED_UPLOADS`

Require uploaded narinfos to be signed by a trusted key. The key must reach only repositories you trust.

- Default: `false`

### `SPINDLE_NIX_CACHE_ATTIC_URL`

atticd URL. Every repository gets its own cache there. Cannot be set with the upload URL. Executors set it too. Reach it over loopback or TLS.

- Default: unset

### `SPINDLE_NIX_CACHE_ATTIC_KEY_PATH`

PEM file with the RSA private key that signs attic tokens. Set with the attic URL on a standalone spindle or mill; executors ignore it.

- Default: unset

### `SPINDLE_NIX_CACHE_RUN_UPLOAD_MIB`

Raw NAR MiB one run may upload to a repository cache without a limit; with one, twice the limit. Zero is no cap.

- Default: `32768`

### `SPINDLE_NIX_CACHE_MAX_MIB`

MiB all repository caches in attic may hold together, by uncompressed size. Past it, least recently used paths are evicted. Zero is no cap.

- Default: `0`

### `SPINDLE_NIX_CACHE_RETENTION`

Evict repository cache paths unused for this long. Zero turns it off.

- Default: `336h`

### `SPINDLE_NIX_CACHE_MAX_STAGED_MIB`

Upload staging limit, in MiB. Must be greater than zero.

- Default: `5120`

### `SPINDLE_NIX_CACHE_MAX_STAGED_OBJECTS`

Upload staging object limit. Must be greater than zero.

- Default: `1024`

## CI cache

### `SPINDLE_CACHE_BACKEND`

`disk` or `s3`. Unset disables the cache.

- Default: unset

### `SPINDLE_CACHE_DISK_DIR`

Directory of the `disk` backend.

- Default: `cache` next to the database

### `SPINDLE_CACHE_S3_BUCKET`

Unversioned bucket of the `s3` backend.

- Default: unset

### `SPINDLE_CACHE_S3_PREFIX`

Key prefix in the bucket.

- Default: `spindle/cache`

### `SPINDLE_CACHE_STORE_ID`

Identity of a shared cache store. A mill places cached workflows only on executors with the same value; unset on a mill disables the cache.

- Default: unset

### `SPINDLE_CACHE_RETENTION`

Time since last use after which an entry is deleted. `0` keeps entries forever.

- Default: `720h`

### `SPINDLE_CACHE_PRUNE_INTERVAL`

Interval between prunes of expired entries, of entries past `SPINDLE_CACHE_MAX_BYTES`, of repository nix caches, and of users and repos over their cache storage quota.

- Default: `1h`

### `SPINDLE_CACHE_MAX_ENTRIES_PER_OWNER`

Entries across all repos of one owner. `0` means unlimited.

- Default: `1000`

### `SPINDLE_CACHE_MAX_BYTES`

Bytes stored across the whole cache. Past it, the least recently used entries not being restored are evicted. `0` means unlimited.

- Default: `0`

## Artifact stores

### `SPINDLE_ARTIFACT_STORES_DISK_DIR`

Directory of the disk store.

- Default: unset

### `SPINDLE_ARTIFACT_STORES_S3_BUCKET`

Bucket of the S3 store.

- Default: unset

### `SPINDLE_ARTIFACT_STORES_S3_REGION`

Region of the S3 store.

- Default: `us-east-1`

### `SPINDLE_S3_LOG_BUCKET`

Deprecated alias of `SPINDLE_ARTIFACT_STORES_S3_BUCKET`.

- Default: unset

## Quotas

### `SPINDLE_QUOTA_{USER,REPO}_WORKFLOWS`

Concurrent workflows. `0` means unlimited, negative is rejected.

- Default: `0`

### `SPINDLE_QUOTA_{USER,REPO}_VCPUS`

Concurrent vCPUs. `0` means unlimited, negative is rejected.

- Default: `0`

### `SPINDLE_QUOTA_{USER,REPO}_MEMORY_MIB`

Concurrent memory, in MiB. A microVM workflow counts its image's memory. `0` means unlimited, negative is rejected.

- Default: `0`

### `SPINDLE_QUOTA_{USER,REPO}_DISK_MIB`

Concurrent disk, in MiB. `0` means unlimited, negative is rejected.

- Default: `0`

### `SPINDLE_QUOTA_{USER,REPO}_CACHE_STORAGE_MIB`

Cache storage, in MiB, for repository nix cache paths and `cache:` entries together. Up to twice the limit is accepted, and the prune evicts the least recently used of either back under it. `0` means unlimited, negative is rejected.

- Default: `5120` for users, `0` for repos

### `SPINDLE_QUOTA_{USER,REPO}_WEBHOOKS`

Webhooks. `0` means unlimited, negative is rejected.

- Default: `0`

### `SPINDLE_QUOTA_{USER,REPO}_CI_MINUTES_MONTHLY`

CI minutes per calendar month. `0` means unlimited, negative is rejected.

- Default: `0`

### `SPINDLE_QUOTA_{USER,REPO}_WORKFLOW_VCPUS`

vCPUs a single workflow may request. A bigger one is refused rather than queued. `0` means unlimited, negative is rejected.

- Default: `0`

### `SPINDLE_QUOTA_{USER,REPO}_WORKFLOW_MEMORY_MIB`

Memory a single workflow may request, in MiB. A bigger one is refused rather than queued. `0` means unlimited, negative is rejected.

- Default: `0`

### `SPINDLE_QUOTA_{USER,REPO}_WORKFLOW_DISK_MIB`

Disk a single workflow may request, in MiB. A bigger one is refused rather than queued. `0` means unlimited, negative is rejected.

- Default: `0`

## OIDC

### `SPINDLE_OIDC_ISSUER`

`iss` claim of workflow ID tokens. Must be set with `SPINDLE_OIDC_KEY_PATH`.

- Default: unset

### `SPINDLE_OIDC_KEY_PATH`

PEM file with an EC P-256 private key. Must be set with `SPINDLE_OIDC_ISSUER`.

- Default: unset

### `SPINDLE_OIDC_KEY_ID`

`kid` header. Defaults to the RFC 7638 thumbprint of the key.

- Default: key thumbprint

See [OIDC federation](/docs/spindles/oidc/) for choosing the issuer and
setting up providers.

## Mill and executors

### `SPINDLE_MILL_URL`

Mill websocket endpoint. Required in executor, rejected in other roles.

- Default: unset
- Role: executor

### `SPINDLE_MILL_SHARED_SECRET`

Executor token for the mill. Required in executor.

- Default: unset
- Role: executor

### `SPINDLE_MILL_SEATS`

Seats advertised to the mill.

- Default: `4`
- Role: executor

### `SPINDLE_MILL_LABELS`

Capability labels advertised to the mill.

- Default: unset
- Role: executor

### `SPINDLE_MILL_ARTIFACT_STORE`

Name of the artifact store shared by the mill and its executors. Optional when exactly one store is configured.

- Default: unset
- Role: mill, executor

### `SPINDLE_MILL_MAX_PENDING`

Pending job queue limit.

- Default: `100`
- Role: mill

### `SPINDLE_MILL_RECONNECT_GRACE`

Reconnect window of an executor before its leases fail.

- Default: `45s`
- Role: mill

### `SPINDLE_MILL_CANCEL_ACK_TIMEOUT`

Wait for an executor to acknowledge a cancel.

- Default: `10s`
- Role: mill

### `SPINDLE_MILL_CANCEL_TEARDOWN_TIMEOUT`

Wait for a cancelled job to tear down.

- Default: `10m`
- Role: mill

### `SPINDLE_MILL_DRAIN_TIMEOUT`

Drain time on shutdown. Must be greater than zero.

- Default: `20m`
- Role: all

### `SPINDLE_MILL_JUMP_LISTEN_ADDR`

SSH jump listen address for debug sessions on executors. Requires `SPINDLE_MILL_JUMP_HOST_KEY_PATH`.

- Default: unset
- Role: mill

### `SPINDLE_MILL_JUMP_HOST_KEY_PATH`

Host key of the jump listener.

- Default: unset
- Role: mill

### `SPINDLE_MILL_DEBUG_EXECUTOR_PORT`

Executor debug SSH port that the jump host forwards to.

- Default: `2223`
- Role: mill

### `SPINDLE_MILL_MAX_JUMP_CONNECTIONS`

Concurrent jump connections. Must be greater than zero when the jump listener is set.

- Default: `128`
- Role: mill

## Scheduled workflows

### `SPINDLE_SCHEDULE_MINIMUM_INTERVAL`

Shortest schedule interval. Must be a positive whole number of minutes.

- Default: `5m`

### `SPINDLE_SCHEDULE_CONCURRENCY`

Scheduled runs started at once. Must be greater than zero.

- Default: `4`

## cilogs

### `CILOGS_LISTEN_ADDR`

SSH listen address.

- Default: `0.0.0.0:3333`

### `CILOGS_HOST_KEY_PATH`

Host key path, created when missing. Unset uses `./id_ed25519`.

- Default: unset

### `CILOGS_PLC_URL`

PLC directory for DID resolution.

- Default: `https://plc.directory`

### `CILOGS_DEV`

`true` allows plain HTTP and private-network addresses.

- Default: unset

## Telemetry

### `SPINDLE_TRACING_ENDPOINT`

OTLP/HTTP endpoint for traces. Unset disables tracing.

- Default: unset

### `SPINDLE_TRACING_SERVICE_NAME`

Service name on traces.

- Default: `spindle`

### `SPINDLE_TRACING_SAMPLE_RATIO`

Sampling ratio, 0 to 1.

- Default: `1`

### `SPINDLE_TRACING_INSECURE`

Use plain HTTP to the collector.

- Default: `false`

### `SPINDLE_LOGGING_ENDPOINT`

OTLP/HTTP endpoint for logs. Unset keeps logs on stderr.

- Default: unset

### `SPINDLE_LOGGING_SERVICE_NAME`

Service name on logs.

- Default: `spindle`

### `SPINDLE_LOGGING_INSECURE`

Use plain HTTP to the collector.

- Default: `false`
