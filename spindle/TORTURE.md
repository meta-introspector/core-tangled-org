# spindle torture

load, abuse and recovery scenarios for spindle's control plane: the job queue,
jetstream ingestion, hydrant catch-up, repo membership, retries, notify
handling, webhooks, logs, admission and quotas. it is not about how many
workflows an engine can run, every scenario uses a fake engine that only
sleeps and prints, so no number here says anything about vms.

## how it works

the scenarios are go tests in `spindle/torture_*_test.go` behind the
`torture` build tag. each one boots a real spindle in process (`New`, `Start`,
the real router, xrpc handlers, jetstream client, db and job workers) against:

- fake knots (`tortureKnot`) that serve records and git over http-backend,
  sign service auth with real keys as `did:web` on loopback, and also play
  every owner's pds. they have knobs for latency, outages and git failures
- the fake jetstream and fake hydrant from `fakes_test.go` / `hydrant_test.go`
- one in-memory identity directory for every did, so there's no plc. it has
  no cache, so where a scenario counts lookups or purges, remember the real
  resolver caches
- a knot2-faithful outbox (`knotOutbox`): one delivery in flight per spindle,
  oldest first, backoff 1s doubling to 60s without jitter, 4xx drops

spindle runs with production config defaults except dev mode, which loopback
knots need and which also skips netguard.

running in process is what lets a scenario read the queue depth, swap in the
fake engine and hydrant, and restart spindle on the same db. the fakes share
the process, so cpu and rss numbers include them.

## running

the build needs cgo, sqlite and the hydrant ffi like the normal spindle tests.

```sh
go test -tags 'torture libsqlite3' -c -o /tmp/torture.test ./spindle/
cd spindle
/tmp/torture.test -test.run 'TestTorture/notify-outbox-flush' -test.v -test.timeout 20m \
  -torture.out /tmp/torture.jsonl
```

on a shared box, cap it:

```sh
systemd-run --user --scope -p MemoryMax=4G -p CPUQuota=800% -- /tmp/torture.test ...
```

flags:

- `-test.run 'TestTorture/<name>'` picks scenarios, `TestTorture` runs all
- `-torture.out <file>` appends one json line per scenario
- `-torture.scale 2` doubles every load param (repos, knots, events)
- `-torture.set repos=200,step_ms=500` sets params directly, they're listed in
  each result's `params`
- `-torture.log warn` prints spindle logs from that level, the default is
  `error`. warnings and errors are counted per message in `errors` either way

## results

each json line has `params`, `metrics` (latency percentiles as `_p50_ms` ..
`_max_ms`, every sampled gauge as `_start` / `_max` / `_end` /
`_slope_per_min`), `errors` (http answers and log messages by kind) and
`invariants`, each one a thing spindle should do. a broken invariant fails
the test and sets `pass: false`. some invariants are expected to fail until
the finding they name is fixed, that's what they're for.

sampled gauges: goroutines, heap_mb, rss_mb, fds, queued_jobs, pipelines,
repo_retries, db_mb, engine_running, plus whatever a scenario adds.

## scenarios

- `notify-outbox-flush`: many knots come back with full outboxes and send them the knot2 way. baseline, should pass
- `notify-flood`: one knot ignores the outbox rules and blasts concurrent notifies with replays, past the per-knot and global caps
- `notify-sybil`: hostile hosts hold the notify slots with notifies for unknown repos while legit knots flush
- `notify-bad-tokens`: forged signatures, wrong audience and expired tokens naming a real knot, and a knot whose did lookup fails
- `notify-poison`: a push the knot refuses to serve sits at the head of a knot's outbox
- `notify-stripe-lock`: one repo's git fetch hangs while other repos on the same repo lock stripe push and ingest
- `webhooks-hang`: webhook targets that never answer next to healthy ones
- `ingest-hostile-manifests`: unadmitted dids post manifests naming this spindle from slow or knotless hosts
- `ingest-gap-catchup`: a jetstream gap forces a catch-up, a second gap lands in the middle of it
- `ingest-collab-churn`: a burst of collaborator grants and revokes on one repo, then a repo past the 3200 collaborator page cap
- `ingest-retry-herd`: knots down while live events arrive, then all retries fall due together
- `ingest-manifest-flap`: an owner flips a repo's manifest between this spindle and another
- `queue-backlog`: thousands of queued jobs, dequeue and drain cost against queue depth
- `queue-fairness`: one owner floods the queue while small owners push a few
- `queue-restart-mid-run`: clean restart and crash restart with workflows running, plus dequeue errors and wake races
- `logs-flood`: huge logs, logs without newlines, long lines written in small chunks, many workflows waiting for slots
- `logs-subscribers`: log stream subscriber herds, readers that stop reading, churn, repeated params, huge client messages, archived replays
- `db-growth`: steady pipelines for a few minutes, db and log growth and query cost against history
- `http-slowloris`: connections that drip headers or bodies to a listener configured like the real one
- `big-bodies`: huge json bodies to authed endpoints
- `quota-churn`: a real quota manager with tight limits, many owners waiting
- `describe-abuse`: unauthenticated workflow describes of attacker source repos, legacy pipeline listing with a huge limit
- `ban-restart`: thousands of bans and what they cost a restart
- `ban-allowlist-semantics`: what bans and allow-list removal actually cut off
- `auth-resolve-abuse`: bad tokens from unseen issuers and their did resolution cost
- `unknown-repo-stripes`: made-up repos on a stalling knot against legit refreshes
- `soak`: steady mixed pushes and collaborator churn for minutes, checks nothing grows

invariant names carry the id of the problem they check, like ING-1 or N2, so a failure can be traced to its cause.
