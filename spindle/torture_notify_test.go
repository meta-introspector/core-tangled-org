//go:build torture

package spindle

import (
	"context"
	"fmt"
	"math/rand/v2"
	"net/http"
	"strings"
	"sync"
	"sync/atomic"
	"time"

	"github.com/bluesky-social/indigo/atproto/syntax"
)

type pushDelivery struct {
	repo   *tortureRepo
	ref    string
	oldSha string
	newSha string
}

type deliveryStats struct {
	first    latencies
	accepted latencies
	attempts atomic.Int64
	dropped  atomic.Int64
	statuses sync.Map
}

func (st *deliveryStats) saw(status int) {
	n, _ := st.statuses.LoadOrStore(statusKind(status), new(atomic.Int64))
	n.(*atomic.Int64).Add(1)
}

func (st *deliveryStats) seen(kind string) int {
	n, ok := st.statuses.Load(kind)
	if !ok {
		return 0
	}
	return int(n.(*atomic.Int64).Load())
}

// 5xx answers that aren't the busy signal, which a knot retries forever
func (st *deliveryStats) serverErrors() int {
	total := 0
	st.statuses.Range(func(k, v any) bool {
		if kind := k.(string); strings.HasPrefix(kind, "http_5") && kind != "http_503" {
			total += int(v.(*atomic.Int64).Load())
		}
		return true
	})
	return total
}

func (st *deliveryStats) report(r *tortureRun, prefix string) {
	r.latency(prefix+"first_attempt", &st.first)
	r.latency(prefix+"accepted", &st.accepted)
	r.metric(prefix+"attempts", float64(st.attempts.Load()))
	r.metric(prefix+"dropped", float64(st.dropped.Load()))
	st.statuses.Range(func(k, v any) bool {
		r.count(prefix+k.(string), int(v.(*atomic.Int64).Load()))
		return true
	})
}

// what knot2's outbox does: one delivery in flight per spindle, oldest first,
// a did.json fetch and a fresh token per attempt, backoff 1s doubling to 60s
// with no jitter that a success clears, and any 4xx but 408/429 drops the event
func (w *tortureWorld) knotOutbox(ctx context.Context, queue []pushDelivery, st *deliveryStats) {
	client := &http.Client{Timeout: time.Minute}
	backoff := time.Duration(0)
	for _, d := range queue {
		start := time.Now()
		for attempt := 1; ctx.Err() == nil; attempt++ {
			if resp, err := client.Get(w.api.URL + "/.well-known/did.json"); err == nil {
				resp.Body.Close()
			}
			st.attempts.Add(1)
			reply := w.notifyWith(ctx, client, d)
			st.saw(reply.status)
			if attempt == 1 {
				st.first.add(reply.elapsed)
			}
			if reply.status == http.StatusOK {
				st.accepted.since(start)
				backoff = 0
				break
			}
			if reply.status >= 400 && reply.status < 500 && reply.status != http.StatusRequestTimeout && reply.status != http.StatusTooManyRequests {
				st.dropped.Add(1)
				break
			}
			backoff = min(max(backoff*2, time.Second), time.Minute)
			sleepCtx(ctx, backoff)
		}
	}
}

// many knots coming back at once, each with its own outbox
func (w *tortureWorld) outboxes(ctx context.Context, queues map[*tortureKnot][]pushDelivery, st *deliveryStats) *latencies {
	var finished latencies
	start := time.Now()
	var wg sync.WaitGroup
	for _, queue := range queues {
		wg.Go(func() {
			w.knotOutbox(ctx, queue, st)
			finished.since(start)
		})
	}
	wg.Wait()
	return &finished
}

// a knot that ignores the outbox rules: many deliveries at once, retrying
// busy answers on its own short backoff
func (w *tortureWorld) flood(ctx context.Context, ds []pushDelivery, concurrency, maxAttempts int, st *deliveryStats) {
	var wg sync.WaitGroup
	work := make(chan pushDelivery)
	for range concurrency {
		wg.Go(func() {
			for d := range work {
				start := time.Now()
				wait := 50 * time.Millisecond
				for attempt := 1; ; attempt++ {
					st.attempts.Add(1)
					reply := w.notifyWith(ctx, http.DefaultClient, d)
					st.saw(reply.status)
					if attempt == 1 {
						st.first.add(reply.elapsed)
					}
					if reply.status == http.StatusOK {
						st.accepted.since(start)
						break
					}
					if (reply.status >= 0 && reply.status < 500) || attempt == maxAttempts || ctx.Err() != nil {
						st.dropped.Add(1)
						break
					}
					sleepCtx(ctx, wait+rand.N(wait))
					wait = min(wait*2, 2*time.Second)
				}
			}
		})
	}
	for _, d := range ds {
		work <- d
	}
	close(work)
	wg.Wait()
}

func (w *tortureWorld) notifyWith(ctx context.Context, client *http.Client, d pushDelivery) notifyReply {
	return w.post(ctx, client, w.token(d.repo.knot), w.notifyBody(d.repo, d.ref, d.oldSha, d.newSha))
}

// every commit as its own push to main, in history order
func pushesOf(repo *tortureRepo, n int) []pushDelivery {
	var out []pushDelivery
	old := zeroSha
	for _, sha := range repo.shas[:n] {
		out = append(out, pushDelivery{repo: repo, ref: "refs/heads/main", oldSha: old, newSha: sha})
		old = sha
	}
	return out
}

func ownerFor(i, perOwner int) syntax.DID {
	return syntax.DID(fmt.Sprintf("did:plc:owner%04d", i/perOwner))
}

func (w *tortureWorld) drained(within time.Duration) bool {
	return w.r.waitFor(within, func() bool {
		// a dequeued job is off the jobs table before the engine counts it as running
		return w.countRows("select count(*) from jobs") == 0 && w.eng.running.Load() == 0 && w.unfinishedWorkflows() == 0
	})
}

// once the queue is empty anything still pending or running is stuck
func (w *tortureWorld) unfinishedWorkflows() float64 {
	return w.countRows(`
		select count(*) from workflow_statuses ws
		where ws.id = (
			select max(id) from workflow_statuses latest
			where latest.pipeline_id = ws.pipeline_id and latest.workflow = ws.workflow
		) and ws.status in ('pending', 'running')`)
}

// knots with repos with pushes, all served before the load starts
func (w *tortureWorld) pushWorld(knots, repos, pushes int, workflows map[string]string) []*tortureRepo {
	for range knots {
		w.addKnot()
	}
	rs := w.addRepos(repos, func(i int) (*tortureKnot, syntax.DID) {
		return w.knots[i%knots], ownerFor(i, 3)
	}, pushes, workflows)
	w.boot()
	seedStart := time.Now()
	if !w.seed(rs, 3*time.Minute) {
		w.r.t.Fatalf("only %d of %d repos served after the jetstream seed", w.servedCount(rs), len(rs))
	}
	w.r.metric("seed_s", time.Since(seedStart).Seconds())
	return rs
}

func (w *tortureWorld) checkPipelines(r *tortureRun, want int, what string) {
	got := int(w.countRows("select count(*) from pipelines"))
	r.check("one pipeline per unique push", got == want, "%d pipelines for %d unique pushes (%s)", got, want, what)
}

func init() {
	// knots coming back with full outboxes, the way knot2 sends them
	registerTorture("notify-outbox-flush", func(r *tortureRun) {
		knots := r.load("knots", 12)
		perKnot := int(r.param("repos_per_knot", 4))
		pushes := int(r.param("pushes", 12))
		dupRate := r.param("dup_rate", 0.1)
		step := "sleep " + r.duration("step", 50*time.Millisecond).String()

		w := newTortureWorld(r)
		w.maxJobs = int(r.param("workers", 8))
		rs := w.pushWorld(knots, knots*perKnot, pushes, map[string]string{"ci.yaml": tortureWorkflow(step)})
		baseGoroutines := r.gaugeValue("goroutines")

		queues := map[*tortureKnot][]pushDelivery{}
		unique := 0
		for _, repo := range rs {
			for _, d := range pushesOf(repo, pushes) {
				queues[repo.knot] = append(queues[repo.knot], d)
				unique++
				// a knot that lost its ack resends, so the same push comes twice
				if rand.Float64() < dupRate {
					queues[repo.knot] = append(queues[repo.knot], d)
				}
			}
		}
		// repos on one knot interleave like real pushes would
		for _, q := range queues {
			rand.Shuffle(len(q), func(i, j int) {
				if q[i].repo != q[j].repo {
					q[i], q[j] = q[j], q[i]
				}
			})
		}

		var st deliveryStats
		start := time.Now()
		finished := w.outboxes(context.Background(), queues, &st)
		r.metric("flush_s", time.Since(start).Seconds())
		st.report(r, "notify_")
		r.latency("knot_finished", finished)

		drained := w.drained(5 * time.Minute)
		r.metric("drain_s", time.Since(start).Seconds())
		r.check("queue drains", drained, "jobs=%v running=%d", w.countRows("select count(*) from jobs"), w.eng.running.Load())
		r.check("no delivery dropped", st.dropped.Load() == 0, "%d deliveries dropped by the knot", st.dropped.Load())
		r.check("no server errors besides busy", st.serverErrors() == 0, "%d 5xx answers that weren't 503", st.serverErrors())
		w.checkPipelines(r, unique, fmt.Sprintf("%d deliveries", st.attempts.Load()))
		r.check("nothing left unfinished", w.unfinishedWorkflows() == 0, "%v workflows not finished", w.unfinishedWorkflows())
		r.settles("goroutines", baseGoroutines+20, 30*time.Second)
	})

	// one knot that ignores the outbox discipline and blasts the per-knot and global caps
	registerTorture("notify-flood", func(r *tortureRun) {
		repos := r.load("repos", 16)
		pushes := int(r.param("pushes", 10))
		concurrency := int(r.param("concurrency", 64))
		replays := r.param("replay_rate", 0.5)
		step := "sleep " + r.duration("step", 20*time.Millisecond).String()

		w := newTortureWorld(r)
		w.maxJobs = int(r.param("workers", 8))
		rs := w.pushWorld(1, repos, pushes, map[string]string{"ci.yaml": tortureWorkflow(step)})
		baseGoroutines := r.gaugeValue("goroutines")

		var ds []pushDelivery
		for _, repo := range rs {
			ds = append(ds, pushesOf(repo, pushes)...)
		}
		unique := len(ds)
		for _, d := range ds[:unique] {
			if rand.Float64() < replays {
				ds = append(ds, d)
			}
		}
		rand.Shuffle(len(ds), func(i, j int) { ds[i], ds[j] = ds[j], ds[i] })

		var st deliveryStats
		start := time.Now()
		w.flood(context.Background(), ds, concurrency, 40, &st)
		took := time.Since(start)
		st.report(r, "notify_")
		r.rate("notify_delivered", len(ds), took)
		r.metric("busy_ratio", float64(st.seen("http_503"))/float64(st.attempts.Load()))

		r.check("queue drains", w.drained(5*time.Minute), "jobs=%v running=%d", w.countRows("select count(*) from jobs"), w.eng.running.Load())
		r.check("every delivery accepted", st.dropped.Load() == 0, "%d deliveries gave up", st.dropped.Load())
		r.check("no server errors besides busy", st.serverErrors() == 0, "%d 5xx answers that weren't 503", st.serverErrors())
		w.checkPipelines(r, unique, fmt.Sprintf("%d deliveries", len(ds)))
		r.check("nothing left unfinished", w.unfinishedWorkflows() == 0, "%v workflows not finished", w.unfinishedWorkflows())
		r.settles("goroutines", baseGoroutines+20, 30*time.Second)
	})
}
