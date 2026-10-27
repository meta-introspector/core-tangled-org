---
title: Tangled API
description:
  The public API every Tangled web app reads from, with its XRPC
  endpoints, read-after-write with awaitRecord, configuration and
  warm-up.
---

The Tangled API is the public API for everything on the network:
repositories, issues, pull requests, profiles, stars, search.
Ours is at `https://api.tangled.org`. It's served by
[bobbin](/docs/components/bobbin/), which you can self-host to run your own.

Bobbin builds every index in memory by replaying
[hydrant](/docs/components/bobbin/) on startup, so it has **no database**. It
never accepts record writes: clients write to the PDS or knot, then ask
bobbin to confirm the write is indexed.

```sh
$ curl "https://api.tangled.org/xrpc/org.tangled.repo.getRepoByName?owner=did:plc:alice&name=proj"
```

## Configuration

Bobbin reads a TOML file given with `--config` (or `BOBBIN_CONFIG`),
falling back to `/etc/bobbin/config.toml`. Every key has a `BOBBIN_*`
env var, and env vars win over the file. Unknown `BOBBIN_*` variables
print a warning.

```sh
bobbin config-template > config.toml   # commented template
bobbin --config config.toml validate   # check without starting
bobbin --config config.toml
```

Minimal config:

```toml
[hydrant]
url = "wss://hydrant.example.com"

[slingshot]
url = "https://hydrant.example.com"

[service_auth]
did = "did:web:api.example.com"
```

| Key                                   | Env var                                      | Default                        | Description                                                                                                         |
| ------------------------------------- | -------------------------------------------- | ------------------------------ | ------------------------------------------------------------------------------------------------------------------- |
| `server.binds`                        | `BOBBIN_BIND`                                | `127.0.0.1:8090`, `[::1]:8090` | Listen addresses. Env: comma-separated.                                                                             |
| `server.shutdown_grace_secs`          | `BOBBIN_SHUTDOWN_GRACE_SECS`                 | `30`                           | Drain time after SIGTERM.                                                                                           |
| `server.debug_bind`                   | `BOBBIN_DEBUG_BIND`                          | empty (off)                    | Loopback address for `/debug/mem` and `/debug/heap`.                                                                |
| `server.trusted_proxies`              | `BOBBIN_TRUSTED_PROXIES`                     | empty                          | Proxy IPs/CIDRs. From these, bobbin reads `x-forwarded-for` and forwards the client address to knots and knotmirror. |
| `server.cors_origins`                 | `BOBBIN_CORS_ORIGINS`                        | empty (off)                    | Allowed browser origins, or `*`.                                                                                    |
| `hydrant.url`                         | `BOBBIN_HYDRANT_URL`                         | `http://127.0.0.1:13010`       | Hydrant base URL. `http(s)` is rewritten to `ws(s)`.                                                                |
| `hydrant.start_cursor`                | `BOBBIN_START_CURSOR`                        | `0`                            | Cursor for the first connect. Reconnects resume after the last cursor seen.                                         |
| `ingest.parallelism`                  | `BOBBIN_INGEST_PARALLELISM`                  | `16`                           | Concurrent record and identity resolves during ingest.                                                              |
| `ingest.idle_promote_min_events`      | `BOBBIN_INGEST_IDLE_PROMOTE_MIN_EVENTS`      | `256`                          | Events processed before a quiet stream may mark bobbin ready. Set `1` in dev.                                       |
| `ingest.author_fill_concurrency`      | `BOBBIN_INGEST_AUTHOR_FILL_CONCURRENCY`      | `8`                            | Repos whose ticket authors are asked of the mirror at once.                                                         |
| `ingest.author_fill_max_hold_secs`    | `BOBBIN_INGEST_AUTHOR_FILL_MAX_HOLD_SECS`    | `30`                           | How long an author fill retries a failing mirror, and how long readiness waits on fills.                            |
| `ingest.author_held_docs_max`         | `BOBBIN_INGEST_AUTHOR_HELD_DOCS_MAX`         | `20000`                        | Ticket search docs held back until their author is known. Past this they're indexed with the latest editor.         |
| `backpressure.per_request_anon_bytes` | `BOBBIN_BACKPRESSURE_PER_REQUEST_ANON_BYTES` | `2097152`                      | Estimated memory per heavy request, used to size the in-flight cap.                                                 |
| `backpressure.adjust_interval_ms`     | `BOBBIN_BACKPRESSURE_ADJUST_INTERVAL_MS`     | `500`                          | How often memory pressure is sampled.                                                                               |
| `backpressure.relieve_below_ratio`    | `BOBBIN_BACKPRESSURE_RELIEVE_BELOW_RATIO`    | `0.85`                         | Below this `memory.current/memory.max`, the cap grows.                                                              |
| `backpressure.tighten_above_ratio`    | `BOBBIN_BACKPRESSURE_TIGHTEN_ABOVE_RATIO`    | `0.92`                         | Above this, the cap shrinks and allocator arenas are purged.                                                        |
| `backpressure.reserved_index_bytes`   | `BOBBIN_BACKPRESSURE_RESERVED_INDEX_BYTES`   | `67108864`                     | Memory held back for index growth.                                                                                  |
| `slingshot.url`                       | `BOBBIN_SLINGSHOT_URL`                       | `http://127.0.0.1:13011`       | Slingshot-compatible `getRecord` and `resolveMiniDoc`. Hydrant serves both.                                         |
| `service_auth.did`                    | `BOBBIN_SERVICE_DID`                         | required                       | Bobbin's DID, the `aud` for service-auth calls.                                                                     |
| `record_cache.lru_bytes`              | `BOBBIN_RECORD_LRU_BYTES`                    | `67108864`                     | Record cache size.                                                                                                  |
| `search.heap_bytes`                   | `BOBBIN_SEARCH_HEAP_BYTES`                   | `50000000`                     | Full-text index writer heap.                                                                                        |
| `codesearch.zoekt_url`                | `BOBBIN_CODESEARCH_ZOEKT_URL`                | unset                          | zoekt-webserver origin. Unset disables `searchCode`.                                                                |
| `codesearch.zoekt_auth`               | `BOBBIN_CODESEARCH_ZOEKT_AUTH`               | unset                          | `user:pass` for zoekt.                                                                                              |
| `mirror.url`                          | `BOBBIN_MIRROR_URL`                          | unset                          | Knotmirror origin. Unset disables git endpoints.                                                                     |
| `mirror.breaker_threshold`            | `BOBBIN_MIRROR_BREAKER_THRESHOLD`            | 3                              | Failures in a row before requests to the mirror stop for the cooldown.                                              |
| `mirror.breaker_cooldown_secs`        | `BOBBIN_MIRROR_BREAKER_COOLDOWN_SECS`        | 30                             | Seconds requests to the mirror stay stopped after the breaker opens.                                                |
| `pocket.url`                          | `BOBBIN_POCKET_URL`                          | unset                          | Pocket origin. Unset disables preference endpoints. Missing from `example.toml`.                                    |
| `log.format`                          | `BOBBIN_LOG_FORMAT`                          | `text`                         | `text` or `json`.                                                                                                   |
| `log.filter`                          | `BOBBIN_LOG`                                 | `info`                         | Log filter directive.                                                                                               |
| `otlp.endpoint`                       | `BOBBIN_OTLP_ENDPOINT`                       | unset                          | OTLP/HTTP collector for logs and metrics.                                                                           |
| `otlp.auth`                           | `BOBBIN_OTLP_AUTH`                           | unset                          | `user:pass` for the collector.                                                                                      |
| `otlp.service_name`                   | `BOBBIN_OTLP_SERVICE_NAME`                   | `bobbin`                       | Reported service name.                                                                                              |
| `posthog.api_key`                     | `BOBBIN_POSTHOG_API_KEY`                     | empty (off)                    | Analytics key.                                                                                                      |
| `posthog.host`                        | `BOBBIN_POSTHOG_HOST`                        | `https://eu.i.posthog.com`     | Analytics host.                                                                                                     |
| `posthog.environment`                 | `BOBBIN_POSTHOG_ENV`                         | `dev`                          | Analytics environment tag.                                                                                          |

The backpressure loop only runs when bobbin detects a cgroup memory
limit.

## Endpoints

All methods are `GET /xrpc/<nsid>` unless noted. Errors are
`{"error", "message"}` JSON. [XRPC Methods](/docs/reference/xrpc/#bobbin)
lists every method.

### Single lookups

Repositories by owner and name, by repository DID, or by manifest URI:

```sh
curl "$BOBBIN/xrpc/org.tangled.repo.getRepoByName?owner=did:plc:alice&name=proj"
curl "$BOBBIN/xrpc/org.tangled.repo.getRepoByRepoDid?repoDid=did:plc:repoxyz"
```

A ticket, with its view (state, labels, author taken from
`x-tngl-editor`):

```sh
curl "$BOBBIN/xrpc/org.tangled.track.getTicketView?uri=at://did:plc:repoxyz/org.tangled.track.ticket/3lzq4w5qk2c2a"
```

`org.tangled.actor.getProfile` takes the profile record URI
(`actor=at://did:plc:alice/org.tangled.actor.profile/self`), not a bare
handle.

### Lists and counts

Aggregations come in `list*`/`count*` pairs keyed on a `subject`, with
`*By` variants keyed on the author. Lists take `cursor` or `offset`,
`limit`, and `order` (`asc`/`desc`).

```sh
curl "$BOBBIN/xrpc/org.tangled.repo.listIssues?subject=did:plc:repoxyz&state=open&limit=20"
curl "$BOBBIN/xrpc/org.tangled.feed.countStars?subject=did:plc:repoxyz"
```

Bobbin checks the subject shape per kind. Passing an AT URI where a DID
is required returns `400 InvalidRequest`.

Patches of a pull request (unstable):

```sh
curl "$BOBBIN/xrpc/org.tangled.temp.review.listPatches?ticket=at://did:plc:repoxyz/org.tangled.track.ticket/3lzq4w5qk2c2a"
```

### Search

Full text over profiles, manifests, tickets, comments, strings and label
definitions. Filters: `nsid`, `author`, `repo`, `since`, `until`.

```sh
curl "$BOBBIN/xrpc/org.tangled.search.query?q=flake&nsid=org.tangled.track.ticket&limit=10"
```

`org.tangled.temp.search.searchCode` queries zoekt. It needs service
auth with `aud` = `BOBBIN_SERVICE_DID`, and returns
`501 MethodNotImplemented` when no zoekt URL is set.

### Git

Git reads and merge writes are proxied to knotmirror by repository DID:

```sh
curl "$BOBBIN/xrpc/org.tangled.temp.git.listBranches?repo=did:plc:repoxyz"
```

Writes (`sh.tangled.git.mergeCommit`, `org.tangled.temp.git.mergeCommit`,
`deleteBranch`, `syncFork`) are POSTs that carry the user's
service-auth token through to the knot.

### Notifications and enrichment

`org.tangled.temp.notification.listRecipients?subject=<did or at-uri>`
returns the DIDs subscribed to a subject; deliberi uses it.
`POST org.tangled.query.enrichResponse` adds counts, viewer state and
repository summaries to a client's response.

## awaitRecord

Bobbin is eventually consistent: a record written to a PDS or knot
reaches it through hydrant a moment later. After writing, call
`awaitRecord` with the record's URI and CID:

```sh
$ curl "$BOBBIN/xrpc/org.tangled.bobbin.awaitRecord?uri=at://did:plc:alice/org.tangled.feed.star/3lzq5…&cid=bafyrei…"
{"status":"indexed","cid":"bafyrei…"}
```

- `status` is `indexed`, `deleted`, or `rejected`. A rejection carries
  `reason` (`unknownCollection`, `undecodable`, `missingBody`,
  `notIndexed`) and may carry `detail`.
- If the record doesn't settle within 5 seconds, the call returns
  `504 NotSettled`. The write still happened; retry or reload later.
- The URI must use a DID authority, not a handle, and an `sh.tangled.*`
  or `org.tangled.*` collection.

The web app calls it after every write so the next page load shows the
change.

## Warm-up and coverage

On every start bobbin replays hydrant from `hydrant.start_cursor`. Until
it catches up it serves requests, but counts are lower bounds, and
`/_ready` plus some listings return `503 Warming`.

```sh
$ curl "$BOBBIN/xrpc/org.tangled.bobbin.getCoverage"
{"ready":false,"eventsProcessed":45588,"lastCursor":51658}
```

Bobbin becomes ready when it reaches hydrant's `/stream/head`, or when
the stream goes quiet after `ingest.idle_promote_min_events` events. A
replay from a populated hydrant takes minutes. A brand-new hydrant first
has to backfill from PDSes and knots, which takes much longer.

A backfilled ticket only names whoever wrote its latest version, so
bobbin asks knotmirror (`org.tangled.temp.repo.listRecordOrigins`) who opened each
ticket in that repo, and keeps the ticket out of search until it knows.
Readiness also waits for those lookups, for at most
`ingest.author_fill_max_hold_secs`.

If hydrant goes away, list and count results stop advancing. If
slingshot is unreachable, single lookups fail with `502`.

[Hydrant and Bobbin](/docs/components/bobbin/) explains the design, and
[Run an index](/docs/self-hosting/indexer/)
covers deployment.
