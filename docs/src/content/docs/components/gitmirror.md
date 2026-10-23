---
title: Gitmirror
description:
  The git mirror that serves code browsing and performs merges for the
  web app.
---

Gitmirror is a Rust service (`gitmirror/`) that keeps a copy of every
Tangled repo's git data and answers git read requests, so browsing code
doesn't hit your knot. It also performs merges and branch deletes on
your behalf. Knot operators don't need to run it; it is network-wide
infrastructure behind [bobbin](/components/bobbin/).

## How it stays in sync

1. A knot writes an `org.tangled.git.refs/self` record after every push.
2. Hydrant collects it; gitmirror reads it from hydrant's `/stream` and
   stores the ref set in Postgres.
3. Any other `org.tangled.*` record event whose atproto commit `rev` is
   newer than the stored one also queues a resync, so record-only writes
   (issues, comments) reach the mirror without a push.
4. A sync worker resolves the repo DID's knot from its DID document and
   fetches the new objects into a bare repo under `GITMIRROR_SCAN_PATH`:
   the branches and tags from the refs record, plus `refs/cobs/*`.

Sync runs with a global limit (`GITMIRROR_SYNC_CONCURRENCY`, default 8),
a per-knot limit (`GITMIRROR_SYNC_PER_KNOT_CONCURRENCY`, default 4) and
backoff, so one slow knot doesn't stall the rest. The knot stays
authoritative: if the mirror is behind or down, the repo itself is
unaffected, but browsing shows stale data or errors.

The hydrant gitmirror reads from must include `org.tangled.*` in its
collections and `org.tangled.git.refs` in its signals.

## API

Bobbin forwards these to gitmirror (`BOBBIN_MIRROR_URL`):

| Kind   | Methods                                                                                                                                      |
| ------ | -------------------------------------------------------------------------------------------------------------------------------------------- |
| Reads  | `org.tangled.temp.git.{getArchive, getBlob, getEntry, getMergeBase, getRef, getTree, listBranches, listCommits, listCommitsByRef, listTags}` |
| Reads  | `sh.tangled.git.temp2.{getBlame, getDiff, getInterdiff, mergeCheck}`, `sh.tangled.git.temp.listLanguages`                                    |
| Writes | `sh.tangled.git.mergeCommit`, `org.tangled.temp.git.{deleteBranch, syncFork}`                                                                |

Gitmirror also serves `org.tangled.temp.repo.listRecordOrigins`, which
bobbin calls to find who opened each ticket, and
`sh.tangled.repo.listCobVersions`, from its copy of the record refs.

These are internal, unstable APIs (`temp`); they may change.

## Merges and branch deletes

For a write, the web app mints a service-auth token bound to
`org.tangled.git.receivePack` with the knot as audience. Gitmirror computes the
merge in a scratch repo (rebase strategy) and pushes the result to the
knot with your forwarded token, so the knot applies its normal push
checks. Gitmirror never holds push rights of its own.

## Configuration

`gitmirror config-template`, `gitmirror validate` and `gitmirror serve`.
Config comes from `--config` or `GITMIRROR_CONFIG`, then `GITMIRROR_*`
env vars, then `/etc/gitmirror/config.toml`.

| Variable                                                  | Purpose                                                              |
| --------------------------------------------------------- | -------------------------------------------------------------------- |
| `GITMIRROR_DATABASE_URL`                                  | Postgres (required)                                                  |
| `GITMIRROR_SCAN_PATH`                                     | Mirror storage (required)                                            |
| `GITMIRROR_HYDRANT_URL`                                   | Hydrant to follow                                                    |
| `GITMIRROR_SERVICE_DID`                                   | Its `did:web`                                                        |
| `GITMIRROR_BIND`                                          | XRPC listener (default `:9001`); metrics on `GITMIRROR_METRICS_BIND` |
| `GITMIRROR_KNOT_REQUIRE_HTTPS`                            | Refuse plain-HTTP knots (default true)                               |
| `GITMIRROR_MAX_BLOB_BYTES`, `GITMIRROR_MAX_ARCHIVE_BYTES` | Response limits (25 MiB, 1 GiB)                                      |

On NixOS, gitmirror is configured through
`services.tangled.knotmirror.v2.*`.

:::note

The older Go **knotmirror** is transitional. The
`services.tangled.knotmirror` module still runs it next to gitmirror: it
keeps a repo list through tap, crawls knot firehoses, enqueues
code-search indexing, serves legacy `sh.tangled.git.temp.*` calls and
proxies the rest to gitmirror.

::: [Bobbin](/components/bobbin/#hydrant) explains the stream gitmirror
follows.
