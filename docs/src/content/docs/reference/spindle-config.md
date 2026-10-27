---
title: Spindle configuration
description:
  Every SPINDLE_* environment variable, with its default and the role it
  applies to.
---

Spindle is configured entirely through environment variables, read once
at startup by `spindle run` (the default command). There is no config
file. The NixOS module (`services.tangled.spindle`) sets these variables
from its options.

A minimal standalone spindle needs three variables:

```sh
openssl ecparam -name prime256v1 -genkey -noout -out /var/lib/spindle/key.pem
export SPINDLE_SERVER_HOSTNAME=spindle.example.com
export SPINDLE_SERVER_OWNER=did:plc:yourdid
export SPINDLE_SERVER_KEY_PATH=/var/lib/spindle/key.pem
spindle
```

The spindle's identity is `did:web:<SPINDLE_SERVER_HOSTNAME>`, and it
serves the matching DID document at `/.well-known/did.json`. The
document's signing key is the one in `SPINDLE_SERVER_KEY_PATH`. Spindle
never generates it, so back it up and keep it. Startup fails with a
message naming the variable when a required value is missing or two
settings conflict (for example `SPINDLE_OIDC_ISSUER` without
`SPINDLE_OIDC_KEY_PATH`).

Durations use Go syntax (`5m`, `720h`). Lists are comma-separated.

## Role

| Variable             | Default      | Description                                                                                                                                                          |
| -------------------- | ------------ | -------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `SPINDLE_ROLE`       | `standalone` | `standalone` ingests events and runs jobs. `mill` ingests and places jobs on executors but runs nothing. `executor` dials a mill and runs jobs, and ingests nothing. |
| `SPINDLE_LOG_FORMAT` | `text`       | Log format on stderr: `text` or `json`.                                                                                                                              |

`standalone` and `mill` require `SPINDLE_SERVER_OWNER` and
`SPINDLE_SERVER_KEY_PATH`. `executor` requires `SPINDLE_MILL_URL` and
`SPINDLE_MILL_SHARED_SECRET`, and rejects `SPINDLE_MILL_URL` in the other
roles.

## Server

| Variable                             | Default                                           | Description                                                                                                         |
| ------------------------------------ | ------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------- |
| `SPINDLE_SERVER_HOSTNAME`            | required                                          | Public hostname. Repos select this spindle by hostname.                                                             |
| `SPINDLE_SERVER_OWNER`               | required (standalone, mill)                       | DID of the spindle owner, always an admin.                                                                          |
| `SPINDLE_SERVER_ADMINS`              | unset                                             | Comma-separated DIDs of more admins. Admins manage the allow-list, bans, quotas and invite codes.                   |
| `SPINDLE_SERVER_ADMISSION`           | `closed`                                          | `closed` serves admins and the allow-list only. `open` serves anyone who isn't banned. Anything else fails startup. |
| `SPINDLE_SERVER_KEY_PATH`            | required (standalone, mill)                       | PEM file with the EC P-256 private key behind `/.well-known/did.json`. Spindle never generates it.                  |
| `SPINDLE_SERVER_LISTEN_ADDR`         | `0.0.0.0:6555`                                    | HTTP listener for XRPC, `/_health`, `/mill`, `/.well-known/did.json` and OIDC discovery.                            |
| `SPINDLE_SERVER_METRICS_LISTEN_ADDR` | `127.0.0.1:9091`                                  | Prometheus metrics listener.                                                                                        |
| `SPINDLE_SERVER_DB_PATH`             | `spindle.db`                                      | SQLite database: repos, members, pipelines, secrets (sqlite provider), cache metadata, quotas.                      |
| `SPINDLE_SERVER_REPO_DIR`            | `repos`                                           | Where `.tangled/workflows` is sparse-checked-out for each repo.                                                     |
| `SPINDLE_SERVER_JETSTREAM_ENDPOINT`  | `wss://jetstream1.us-west.bsky.network/subscribe` | Jetstream-compatible stream for members, repos, collaborators and pulls. A hydrant `/subscribe` endpoint works.     |
| `SPINDLE_SERVER_PLC_URL`             | `https://plc.directory`                           | PLC directory for DID resolution.                                                                                   |
| `SPINDLE_SERVER_DEV`                 | `false`                                           | Development mode: relaxes repo verification and webhook target checks for local stacks.                             |
| `SPINDLE_SERVER_DEV_EXTRA_HOSTS`     | unset                                             | Declared but not read by the current code.                                                                          |
| `SPINDLE_SERVER_LOG_DIR`             | `/var/log/spindle`                                | Standalone only: used as the disk artifact store when `SPINDLE_ARTIFACT_STORES_DISK_DIR` is unset (with a warning). |
| `SPINDLE_SERVER_MAX_JOB_COUNT`       | `2`                                               | Pipelines that run at once.                                                                                         |
| `SPINDLE_SERVER_REPO_JOB_WORKERS`    | `256`                                             | Repos refreshed at once, including their record marks and pull events. One knot may use all but a small reserve (an eighth, at least 2) while no other knot has work waiting, and an equal share each once others do. |
| `SPINDLE_SERVER_NOTIFY_SLOTS`        | `64`                                              | Notify events from knots that fetch or sync at once. While no other knot is waiting, one knot may use all but a reserve of the pool (an eighth, at least 2), and once others wait each gets an equal share (at least 2). A knot past its share gets a 503 and its outbox retries. |
| `SPINDLE_SERVER_PRIORITY_NOTIFY_SLOTS` | `0`                                              | Notify slots only the knots in `SPINDLE_SERVER_PRIORITY_KNOTS` can use, on top of their share of the pool above. `0` means a quarter of `SPINDLE_SERVER_NOTIFY_SLOTS`. |
| `SPINDLE_SERVER_PRIORITY_KNOTS`      | unset                                             | Comma-separated knots, as hosts or `did:web:` dids, that get their own repo job workers (and notify slots) no other knot can use, on top of their share of the common pool. |
| `SPINDLE_SERVER_PRIORITY_REPO_JOB_WORKERS` | `0`                                         | Repo job workers only the priority knots use. `0` means a quarter of `SPINDLE_SERVER_REPO_JOB_WORKERS`. Unused when no priority knots are set. |
| `SPINDLE_SERVER_DOCKER_SOCKET`       | unset                                             | Docker socket exposed to nixery workflow containers.                                                                |
| `SPINDLE_SERVER_CORS_ORIGINS`        | unset                                             | Comma-separated origins allowed to call the XRPC API and open the log websocket from a browser, or `*` for any. Unset means CORS is off. |
| `SPINDLE_SERVER_LOGS_ADDR`           | unset                                             | `host:port` of a `cilogs` SSH server that follows this spindle's runs. When a push schedules a pipeline, the spindle answers the knot with `ssh -t -p <port> <host> <repo DID> <commit>`, which the knot prints in the push output. Standalone and mill only. |

## Backfill

Spindle gets live changes from the Jetstream endpoint above. To catch up
on records written before it started following an owner, it starts an
embedded [hydrant](https://tangled.org/ptr.pet/hydrant) for a round of
backfill and shuts it down once every owner is done. Hydrant resolves
each owner through `SPINDLE_SERVER_PLC_URL` and fetches their
`org.tangled.repo.declaration`, `org.tangled.repo.manifest` and
`org.tangled.graph.collaborator` records, so there's no relay to
configure.

| Variable                     | Default   | Description                                                                            |
| ---------------------------- | --------- | -------------------------------------------------------------------------------------- |
| `SPINDLE_SERVER_HYDRANT_DIR` | `hydrant` | Hydrant's database, its API socket and the cursor spindle keeps into its event stream. |

## Secrets

| Variable                                    | Default                 | Description                                                                                                |
| ------------------------------------------- | ----------------------- | ---------------------------------------------------------------------------------------------------------- |
| `SPINDLE_SERVER_SECRETS_PROVIDER`           | `sqlite`                | `sqlite` stores secrets in the spindle database. `openbao` reads and writes them through an OpenBao Proxy. |
| `SPINDLE_SERVER_SECRETS_OPENBAO_PROXY_ADDR` | `http://127.0.0.1:8200` | OpenBao Proxy address.                                                                                     |
| `SPINDLE_SERVER_SECRETS_OPENBAO_MOUNT`      | `spindle`               | KV v2 mount.                                                                                               |

[Secrets With OpenBao](/docs/self-hosting/openbao/) covers the OpenBao setup.

## Nixery engine

| Variable                                            | Default             | Description                                  |
| --------------------------------------------------- | ------------------- | -------------------------------------------- |
| `SPINDLE_NIXERY_PIPELINES_NIXERY`                   | `nixery.tangled.sh` | Nixery host that builds workflow images.     |
| `SPINDLE_NIXERY_PIPELINES_WORKFLOW_TIMEOUT`         | `5m`                | Default workflow timeout.                    |
| `SPINDLE_NIXERY_PIPELINES_MAX_JOB_MEMORY_MB`        | `6144`              | Memory limit per workflow container, in MiB. |
| `SPINDLE_NIXERY_PIPELINES_MAX_CONCURRENT_WORKFLOWS` | `8`                 | Workflow containers running at once.         |

## MicroVM engine

| Variable                                     | Default         | Description                                                                                                     |
| -------------------------------------------- | --------------- | --------------------------------------------------------------------------------------------------------------- |
| `SPINDLE_MICROVM_PIPELINES_IMAGE_DIR`        | unset           | Directory of microVM images. Required to use the engine.                                                        |
| `SPINDLE_MICROVM_PIPELINES_OVERLAY_DIR`      | system temp dir | Where per-workflow temporary disks are created.                                                                 |
| `SPINDLE_MICROVM_PIPELINES_DEFAULT_IMAGE`    | `nixos-x86_64`  | Image used when a workflow sets no `image`.                                                                     |
| `SPINDLE_MICROVM_PIPELINES_AGENT_PORT`       | `10240`         | vsock port the guest agent (shuttle) connects to.                                                               |
| `SPINDLE_MICROVM_PIPELINES_ENABLE_KVM`       | `true`          | Use KVM. Without it guests fall back to slow software emulation.                                                |
| `SPINDLE_MICROVM_PIPELINES_WORKFLOW_TIMEOUT` | `5m`            | Default workflow timeout.                                                                                       |
| `SPINDLE_MICROVM_PIPELINES_AGING_THRESHOLD`  | `30s`           | How long a queued workflow waits before the resource scheduler stops letting smaller requests jump ahead of it. |

Resource limits. `0` disables a limit. `MAX_TOTAL_*` caps the sum over
all running microVMs; `MAX_WORKFLOW_*` caps what one workflow may
request.

| Variable                                            | Default |
| --------------------------------------------------- | ------- |
| `SPINDLE_MICROVM_PIPELINES_MAX_TOTAL_MEMORY_MIB`    | `0`     |
| `SPINDLE_MICROVM_PIPELINES_MAX_TOTAL_VCPUS`         | `0`     |
| `SPINDLE_MICROVM_PIPELINES_MAX_TOTAL_DISK_MIB`      | `0`     |
| `SPINDLE_MICROVM_PIPELINES_MAX_WORKFLOW_MEMORY_MIB` | `0`     |
| `SPINDLE_MICROVM_PIPELINES_MAX_WORKFLOW_VCPUS`      | `0`     |
| `SPINDLE_MICROVM_PIPELINES_MAX_WORKFLOW_DISK_MIB`   | `0`     |

### Cgroups

| Variable                                                     | Default | Description                                                                                             |
| ------------------------------------------------------------ | ------- | ------------------------------------------------------------------------------------------------------- |
| `SPINDLE_MICROVM_PIPELINES_ENABLE_CGROUPS`                   | `false` | Put each workflow's QEMU and slirp4netns in a per-workflow cgroup.                                      |
| `SPINDLE_MICROVM_PIPELINES_CGROUP_PARENT`                    | `self`  | Parent cgroup. `self` resolves to spindle's own cgroup.                                                 |
| `SPINDLE_MICROVM_PIPELINES_CGROUP_PIDS_MAX`                  | `4096`  | Process limit per workflow cgroup.                                                                      |
| `SPINDLE_MICROVM_PIPELINES_CGROUP_SWAP_MAX_MIB`              | unset   | Swap limit per workflow cgroup.                                                                         |
| `SPINDLE_MICROVM_PIPELINES_CGROUP_CPU_MAX_PERCENT`           | `0`     | CPU quota as a percentage of one core. `0` caps each VM at its vCPU count; negative disables the limit. |
| `SPINDLE_MICROVM_PIPELINES_CGROUP_IO_WEIGHT`                 | `0`     | IO weight, 1 to 10000. `0` leaves IO unlimited.                                                         |
| `SPINDLE_MICROVM_PIPELINES_CGROUP_SUPERVISOR_MEMORY_MIN_MIB` | `512`   | `memory.min` for spindle itself, so it isn't OOM-killed before the workflows.                           |

### Debug SSH

| Variable                                            | Default        | Description                                             |
| --------------------------------------------------- | -------------- | ------------------------------------------------------- |
| `SPINDLE_MICROVM_PIPELINES_DEBUG_SSH_ENABLED`       | `false`        | Allow SSH into a failed workflow's VM.                  |
| `SPINDLE_MICROVM_PIPELINES_DEBUG_SSH_LISTEN_ADDR`   | `0.0.0.0:2222` | Debug SSH listener.                                     |
| `SPINDLE_MICROVM_PIPELINES_DEBUG_SSH_HOST`          | unset          | Host shown in the printed SSH command.                  |
| `SPINDLE_MICROVM_PIPELINES_DEBUG_SSH_JUMP_HOST`     | unset          | Jump host included in the printed SSH command.          |
| `SPINDLE_MICROVM_PIPELINES_DEBUG_SSH_HOST_KEY_PATH` | unset          | Host key. Unset generates one next to the database.     |
| `SPINDLE_MICROVM_PIPELINES_DEBUG_SSH_GRACE_PERIOD`  | `5m`           | How long a failed workflow's VM stays up for debugging. |

## Nix cache

Shared Nix binary cache for microVM guests.

| Variable                                   | Default | Description                                                                                                            |
| ------------------------------------------ | ------- | ---------------------------------------------------------------------------------------------------------------------- |
| `SPINDLE_NIX_CACHE_READ_URLS`              | unset   | Binary caches the guest reads from.                                                                                    |
| `SPINDLE_NIX_CACHE_TRUSTED_PUBLIC_KEYS`    | unset   | Trusted public keys for those caches.                                                                                  |
| `SPINDLE_NIX_CACHE_UPLOAD_URL`             | unset   | Cache that paths built in the guest are uploaded to.                                                                   |
| `SPINDLE_NIX_CACHE_REQUIRE_SIGNED_UPLOADS` | `false` | Require uploaded narinfos to be signed by a trusted key. Leave `false` for caches such as ncps that sign on ingestion. |
| `SPINDLE_NIX_CACHE_MAX_STAGED_MIB`         | `5120`  | Upload staging limit, in MiB. Must be positive.                                                                        |
| `SPINDLE_NIX_CACHE_MAX_STAGED_OBJECTS`     | `1024`  | Upload staging object limit. Must be positive.                                                                         |

## CI cache

Backs the workflow-level [`cache`](/docs/spindles/workflows/#cache) field.

| Variable                              | Default                      | Description                                                                                                                                               |
| ------------------------------------- | ---------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `SPINDLE_CACHE_BACKEND`               | unset                        | `disk` or `s3`. Unset disables caching.                                                                                                                   |
| `SPINDLE_CACHE_DISK_DIR`              | `cache` next to the database | Directory for the `disk` backend.                                                                                                                         |
| `SPINDLE_CACHE_S3_BUCKET`             | unset                        | Unversioned bucket for `s3`. Credentials come from the standard AWS chain and need `s3:GetBucketVersioning` besides object access.                        |
| `SPINDLE_CACHE_S3_PREFIX`             | `spindle/cache`              | Key prefix in the bucket.                                                                                                                                 |
| `SPINDLE_CACHE_STORE_ID`              | unset                        | Identity of a physically shared store. Set the same value on a mill and the executors that share it. Without it, mill deployments run workflows uncached. |
| `SPINDLE_CACHE_RETENTION`             | `720h`                       | Time since last restore or save before an entry is deleted. `0` keeps entries forever.                                                                    |
| `SPINDLE_CACHE_PRUNE_INTERVAL`        | `1h`                         | How often expired entries are deleted.                                                                                                                    |
| `SPINDLE_CACHE_MAX_BYTES_PER_OWNER`   | `10737418240`                | Bytes stored across all repos of one owner DID (10 GiB). `0` disables.                                                                                    |
| `SPINDLE_CACHE_MAX_ENTRIES_PER_OWNER` | `1000`                       | Entries across all repos of one owner DID. `0` disables.                                                                                                  |

Only trusted pipelines (not forks) read or write the cache. The mill
owns cache metadata and pruning; executors move objects directly, so a
disk cache must be a shared filesystem.

## Artifact stores

Logs and artifacts. A mill and its executors must share one store.

| Variable                            | Default     | Description                                                               |
| ----------------------------------- | ----------- | ------------------------------------------------------------------------- |
| `SPINDLE_ARTIFACT_STORES_DISK_DIR`  | unset       | Disk store directory.                                                     |
| `SPINDLE_ARTIFACT_STORES_S3_BUCKET` | unset       | S3 store bucket.                                                          |
| `SPINDLE_ARTIFACT_STORES_S3_REGION` | `us-east-1` | S3 region.                                                                |
| `SPINDLE_S3_LOG_BUCKET`             | unset       | Deprecated alias for `SPINDLE_ARTIFACT_STORES_S3_BUCKET`; logs a warning. |

## Quotas

Default limits for every user (`USER`) and every repo (`REPO`). `0`
means unlimited; negative values are rejected. The owner can override
them per DID with `org.tangled.temp.spindle.quota.*` or `spindle quota`.

| Variable                                      | Default | Description           |
| --------------------------------------------- | ------- | --------------------- |
| `SPINDLE_QUOTA_{USER,REPO}_WORKFLOWS`         | `0`     | Concurrent workflows. |
| `SPINDLE_QUOTA_{USER,REPO}_VCPUS`             | `0`     | Concurrent vCPUs.     |
| `SPINDLE_QUOTA_{USER,REPO}_MEMORY_MIB`        | `0`     | Concurrent memory.    |
| `SPINDLE_QUOTA_{USER,REPO}_DISK_MIB`          | `0`     | Concurrent disk.      |
| `SPINDLE_QUOTA_{USER,REPO}_CACHE_STORAGE_MIB` | `0`     | CI cache storage.     |
| `SPINDLE_QUOTA_{USER,REPO}_WEBHOOKS`          | `0`     | Webhooks.             |
| `SPINDLE_QUOTA_{USER,REPO}_CI_MINUTES_MONTHLY` | `0`     | CI minutes per calendar month (UTC), see below. |

`CI_MINUTES_MONTHLY` is consumed rather than held: each finished workflow
adds its wall-clock minutes (rounded up, from when it starts running, not
from when it queues) to the owner and the repo, and a workflow that starts
once either is used up fails with `quota_denied`. Running workflows are
never stopped. A run is billed to the month it finishes, and a workflow
shorter than a minute still costs one full minute. The per-DID override
resource is `ci_minutes_monthly`.

## OIDC

Workflow identity tokens for workflows that declare `audience`. Issuer
and key must be set together.

| Variable                | Default        | Description                                                                       |
| ----------------------- | -------------- | --------------------------------------------------------------------------------- |
| `SPINDLE_OIDC_ISSUER`   | unset          | `iss` claim and discovery base, for example `https://tokens.spindle.example.com`. |
| `SPINDLE_OIDC_KEY_PATH` | unset          | PEM file with an EC P-256 private key.                                            |
| `SPINDLE_OIDC_KEY_ID`   | key thumbprint | `kid` header. Defaults to the RFC 7638 thumbprint.                                |

## Mill and executors

| Variable                               | Default | Role           | Description                                                                                    |
| -------------------------------------- | ------- | -------------- | ---------------------------------------------------------------------------------------------- |
| `SPINDLE_MILL_URL`                     | unset   | executor       | Mill websocket endpoint (`wss://<mill>/mill`).                                                 |
| `SPINDLE_MILL_SHARED_SECRET`           | unset   | executor       | Executor token, from `spindle mill executor token generate`.                                   |
| `SPINDLE_MILL_SEATS`                   | `4`     | executor       | Seats advertised to the mill.                                                                  |
| `SPINDLE_MILL_LABELS`                  | unset   | executor       | Capability labels matched against `runs_on`.                                                   |
| `SPINDLE_MILL_ARTIFACT_STORE`          | unset   | mill, executor | Shared artifact store name. Optional when exactly one store is configured.                     |
| `SPINDLE_MILL_MAX_PENDING`             | `100`   | mill           | Pending job queue limit.                                                                       |
| `SPINDLE_MILL_RECONNECT_GRACE`         | `45s`   | mill           | How long an executor may be gone before its leases fail.                                       |
| `SPINDLE_MILL_CANCEL_ACK_TIMEOUT`      | `10s`   | mill           | Wait for an executor to acknowledge a cancel.                                                  |
| `SPINDLE_MILL_CANCEL_TEARDOWN_TIMEOUT` | `10m`   | mill           | Wait for a cancelled job to tear down.                                                         |
| `SPINDLE_MILL_DRAIN_TIMEOUT`           | `20m`   | all            | Drain time on shutdown. Must be positive.                                                      |
| `SPINDLE_MILL_JUMP_LISTEN_ADDR`        | unset   | mill           | SSH jump listener for debug sessions on executors. Requires `SPINDLE_MILL_JUMP_HOST_KEY_PATH`. |
| `SPINDLE_MILL_JUMP_HOST_KEY_PATH`      | unset   | mill           | Host key for the jump listener.                                                                |
| `SPINDLE_MILL_DEBUG_EXECUTOR_PORT`     | `2223`  | mill           | Executor debug SSH port the jump host forwards to.                                             |
| `SPINDLE_MILL_MAX_JUMP_CONNECTIONS`    | `128`   | mill           | Concurrent jump connections.                                                                   |

## Scheduled workflows

| Variable                            | Default | Description                                                            |
| ----------------------------------- | ------- | ---------------------------------------------------------------------- |
| `SPINDLE_SCHEDULE_MINIMUM_INTERVAL` | `5m`    | Shortest allowed schedule interval. Must be a whole number of minutes. |
| `SPINDLE_SCHEDULE_CONCURRENCY`      | `4`     | Scheduled runs started at once.                                        |

## Telemetry

| Variable                       | Default   | Description                                                   |
| ------------------------------ | --------- | ------------------------------------------------------------- |
| `SPINDLE_TRACING_ENDPOINT`     | unset     | OTLP/HTTP endpoint for traces. Unset disables tracing.        |
| `SPINDLE_TRACING_SERVICE_NAME` | `spindle` | Service name on traces.                                       |
| `SPINDLE_TRACING_SAMPLE_RATIO` | `1`       | Sampling ratio, 0 to 1.                                       |
| `SPINDLE_TRACING_INSECURE`     | `false`   | Plain HTTP to the collector.                                  |
| `SPINDLE_LOGGING_ENDPOINT`     | unset     | OTLP/HTTP endpoint for logs. Unset keeps logs on stderr only. |
| `SPINDLE_LOGGING_SERVICE_NAME` | `spindle` | Service name on logs.                                         |
| `SPINDLE_LOGGING_INSECURE`     | `false`   | Plain HTTP to the collector.                                  |

[Run a spindle](/docs/self-hosting/spindle/) shows these in a
working setup, and [Spindle Internals](/docs/spindles/architecture/) explains
the mill and executor split.
