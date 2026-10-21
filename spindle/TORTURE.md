# spindle torture

load, abuse and recovery scenarios for spindle's control plane: the job queue,
jetstream ingestion, hydrant catch-up, repo membership, retries, notify
handling, webhooks, logs, admission and quotas. it is not about how many
workflows an engine can run, every scenario uses a fake engine that only
sleeps and prints, so no number here says anything about vms.

linux only: rss and fds are read from `/proc`, and a gauge that can't be read
fails the scenario instead of reading as zero.

## how it works

the scenarios are go tests in `spindle/torture_*_test.go` behind the
`torture` build tag. each one boots a real spindle in process (`New`, `Start`,
the real router, xrpc handlers, jetstream client, db and job workers) against:

- fake knots (`tortureKnot`) that serve records and git over http-backend,
  sign service auth with real keys as `did:web` on loopback, and also play
  every owner's pds. they have knobs for latency, outages and git failures
- the fake jetstream and fake hydrant from `fakes_test.go` / `hydrant_test.go`
- one in-memory identity directory for every did behind the same cache the
  real resolver has, so a lookup it counts is a cold fetch. a scenario that
  changes a did doc after spindle looked it up has to set `uncachedIDs`
- a knot2-faithful outbox (`knotOutbox`): one delivery in flight per spindle,
  oldest first, backoff 1s doubling to 60s without jitter, 4xx drops

spindle runs with production config defaults except dev mode, which loopback
knots need and which also skips netguard.

running in process is what lets a scenario read the queue depth, swap in the
fake engine and hydrant, and restart spindle on the same db. the fakes share
the process, so cpu and rss numbers include them.

## running

the build needs cgo, sqlite and the hydrant ffi like the normal spindle tests,
so on a machine without them go through the repo's nix shell first.

```sh
go test -tags 'torture libsqlite3' -c -o /tmp/torture.test ./spindle/
cd spindle
/tmp/torture.test -torture.list
/tmp/torture.test -test.run 'TestTorture/notify-outbox-flush' -test.v -test.timeout 20m \
  -torture.out /tmp/torture.jsonl
```

one scenario takes between a few seconds and about ten minutes, all of them
together about 40 minutes, so give a full run `-test.timeout 90m`.

on a shared box, cap it:

```sh
systemd-run --user --scope -p MemoryMax=4G -p CPUQuota=800% -- /tmp/torture.test ...
```

flags:

- `-torture.list` prints every scenario with what it does and runs none
- `-test.run 'TestTorture/<name>'` picks scenarios, `TestTorture` runs all
- `-torture.out <file>` appends one json line per scenario
- `-torture.scale 2` doubles every load param (repos, knots, events)
- `-torture.set repos=200,step_ms=500` sets params directly, they're listed in
  each result's `params`. only loads and the knobs a check or this doc relies on are
  params, everything else is a literal in the scenario
- `-torture.log warn` prints spindle logs from that level, the default is
  `error`. warnings and errors are counted per message in `errors` either way

## sizing the pools

`pool-sizing` is a measurement, not a pass/fail run. it takes one size per run so it can sit
under `MemoryMax`: `pool` is the repo job pool, `notify` the notify slot count.

```sh
for pool in 16 64 256 1024; do
  /tmp/torture.test -test.run 'TestTorture/pool-sizing' -torture.set pool=$pool,notify=64 -torture.out /tmp/pool.jsonl
done
```

per size it reports idle cost (`idle_rss_mb`, `idle_goroutines`, `idle_fds`) and the cost of a
catch-up over ~5000 repos (60% on one big knot, 30% over four small ones, 10% on a slow one) with
live events and pushes on top: the sampled `rss_mb`, `goroutines`, `fds` and `knots_inflight`
as `_max`, `catchup_s` (boot to the catch-up done), `apply_all_s` (every changed repo applied), `refreshes_per_s`, `notify_accepted_per_s`, `probe_write` latency and
errors. `drain_budget` (default 30m) is how long the catch-up may take, a run that runs out reports no time and fails 'catch-up finished within the budget', so give it a `-test.timeout` past that. its other check is that the slow knot never holds more than its fair share of the pool
while others have repos waiting, measured on the repo pool's own bookkeeping (jobs running per knot against knots with queued jobs).

the defaults (256 repo job workers, 64 notify slots) come from this: behind a 5000-repo catch-up the
live event p99 was ~119s at 16 workers and 2.5s at 256 (~685MB peak rss), 1024 only got it to 1.4s for
~990MB, 1775 fds and 2258 goroutines, and 16 vs 64 notify slots made no real difference.

## results

each json line has `params`, `metrics` (latency percentiles as `_p50_ms` ..
`_max_ms`, every sampled gauge as `_start` / `_max` / `_end` /
`_slope_per_min`), `errors` (http answers and log messages by kind) and
`invariants`, each one a thing spindle should do. a broken invariant or a
failed setup (`t.Fatal`) fails the test and sets `pass: false`. everything
should pass on the current code, so a red scenario is a regression or a new
finding, not a known one.

sampled gauges: goroutines, heap_mb, rss_mb, fds, queued_jobs, pipelines,
repo_retries, db_mb, engine_running, plus whatever a scenario adds.

invariant names often start with the id of the finding they came from
(A1, N2, ING-1, Q1...). those ids are from the audit the scenarios were written
for and aren't defined in the repo, the name and the detail say what is wanted.

pass or fail checks that need no load live in ordinary tests next to the code
they pin, so `go test ./spindle/...` catches them without the tag. the tag is
for what needs scale or time.
