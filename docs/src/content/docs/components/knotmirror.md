---
title: Knotmirror
description:
  The git mirror that serves code browsing and performs merges for the
  web app.
---

Knotmirror is a Rust service (`knotmirror/crates/`) that keeps a copy of every
Tangled repo's git data and answers git read requests, so browsing code
doesn't hit your knot. It also performs merges and branch deletes on
your behalf. Knot operators don't need to run it; it is network-wide
infrastructure behind [bobbin](/docs/components/bobbin/).

## How it stays in sync

1. A knot writes an `org.tangled.git.refs/self` record after every push.
2. Hydrant collects it; knotmirror reads it from hydrant's `/stream` and
   stores the ref set in Postgres.
3. Any other `org.tangled.*` record event whose atproto commit `rev` is
   newer than the stored one also queues a resync, so record-only writes
   (issues, comments) reach the mirror without a push.
4. A sync worker resolves the repo DID's knot from its DID document and
   fetches the new objects into a bare repo under `KNOTMIRROR_SCAN_PATH`:
   the branches and tags from the refs record, plus `refs/cobs/*`.

Sync runs with a global limit (`KNOTMIRROR_SYNC_CONCURRENCY`, default 8),
a per-knot limit (`KNOTMIRROR_SYNC_PER_KNOT_CONCURRENCY`, default 4) and
backoff, so one slow knot doesn't stall the rest. The knot stays
authoritative: if the mirror is behind or down, the repo itself is
unaffected, but browsing shows stale data or errors.

The hydrant knotmirror reads from must include `org.tangled.*` in its
collections and `org.tangled.git.refs` in its signals.

## API

Bobbin forwards these to knotmirror (`BOBBIN_MIRROR_URL`):

| Kind   | Methods                                                                                                                                      |
| ------ | -------------------------------------------------------------------------------------------------------------------------------------------- |
| Reads  | `org.tangled.temp.git.{getArchive, getBlob, getEntry, getMergeBase, getRef, getTree, listBranches, listCommits, listCommitsByRef, listTags}` |
| Reads  | `sh.tangled.git.temp2.{getBlame, getDiff, getInterdiff, mergeCheck}`, `sh.tangled.git.temp.listLanguages`                                    |
| Writes | `sh.tangled.git.mergeCommit`, `org.tangled.temp.git.{deleteBranch, syncFork}`                                                                |

Knotmirror also serves `org.tangled.temp.repo.listRecordOrigins`, which
bobbin calls to find who opened each ticket, and
`sh.tangled.repo.listCobVersions`, from its copy of the record refs.

These are internal, unstable APIs (`temp`); they may change.

## Merges and branch deletes

For a write, the web app mints a service-auth token bound to
`org.tangled.git.receivePack` with the knot as audience. Knotmirror computes the
merge in a scratch repo (rebase strategy) and pushes the result to the
knot with your forwarded token, so the knot applies its normal push
checks. Knotmirror never holds push rights of its own.

## Configuration

`knotmirror config-template`, `knotmirror validate` and `knotmirror serve`.
Config comes from `--config` or `KNOTMIRROR_CONFIG`, then `KNOTMIRROR_*`
env vars, then `/etc/knotmirror/config.toml`.

| Variable                                                    | Purpose                                                               |
| ----------------------------------------------------------- | --------------------------------------------------------------------- |
| `KNOTMIRROR_DATABASE_URL`                                   | Postgres (required)                                                   |
| `KNOTMIRROR_SCAN_PATH`                                      | Mirror storage (required)                                             |
| `KNOTMIRROR_HYDRANT_URL`                                    | Hydrant to follow                                                     |
| `KNOTMIRROR_SERVICE_DID`                                    | Its `did:web`                                                         |
| `KNOTMIRROR_BIND`                                           | XRPC listener (default `:9001`); metrics on `KNOTMIRROR_METRICS_BIND` |
| `KNOTMIRROR_KNOT_REQUIRE_HTTPS`                             | Refuse plain-HTTP knots (default true)                                |
| `KNOTMIRROR_MAX_BLOB_BYTES`, `KNOTMIRROR_MAX_ARCHIVE_BYTES` | Response limits (25 MiB, 1 GiB)                                       |

On NixOS, knotmirror is configured through
`services.tangled.knotmirror`.

:::note

The older Go knotmirror (**knotmirror-legacy**) is transitional. The
`services.tangled.knotmirror` module still runs it next to knotmirror (`legacy.*`): it
keeps a repo list through tap, crawls knot firehoses, enqueues
code-search indexing, serves legacy `sh.tangled.git.temp.*` calls and
proxies the rest to knotmirror.

::: [Bobbin](/docs/components/bobbin/#hydrant) explains the stream knotmirror
follows.
