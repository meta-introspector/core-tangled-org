//go:build torture

package spindle

import (
	"context"
	"encoding/json"
	"fmt"
	"hash/fnv"
	"io"
	"math"
	"net/http"
	"net/http/httptest"
	"sort"
	"strings"
	"sync"
	"sync/atomic"
	"time"

	"github.com/bluesky-social/indigo/atproto/atcrypto"
	"github.com/bluesky-social/indigo/atproto/auth"
	"github.com/bluesky-social/indigo/atproto/syntax"

	"tangled.org/core/api/org_tangled"
	"tangled.org/core/spindle/models"
)

// one owner per knot, because tortureWorld points an owner's pds at the knot of the last repo it added
func (w *tortureWorld) abuseKnots(n int) []*tortureKnot {
	ks := make([]*tortureKnot, n)
	for i := range ks {
		ks[i] = w.addKnot()
	}
	return ks
}

func (w *tortureWorld) abuseRepos(ks []*tortureKnot, tag string, perKnot, commits int, workflows map[string]string) []*tortureRepo {
	return w.addRepos(len(ks)*perKnot, func(i int) (*tortureKnot, syntax.DID) {
		idx := i % len(ks)
		return ks[idx], syntax.DID(fmt.Sprintf("did:plc:%s%d", tag, idx))
	}, commits, workflows)
}

func (w *tortureWorld) abuseServe(r *tortureRun, repos []*tortureRepo) {
	start := time.Now()
	if !w.seed(repos, 3*time.Minute) {
		r.t.Fatalf("only %d of %d repos served after the jetstream seed", w.servedCount(repos), len(repos))
	}
	r.metric("seed_s", time.Since(start).Seconds())
}

// pushes from..to of one repo as consecutive pushes to main
func abusePushes(repo *tortureRepo, from, to int) []pushDelivery {
	var out []pushDelivery
	for i := from; i < to; i++ {
		old := zeroSha
		if i > 0 {
			old = repo.shas[i-1]
		}
		out = append(out, pushDelivery{repo: repo, ref: "refs/heads/main", oldSha: old, newSha: repo.shas[i]})
	}
	return out
}

// repos on one knot take turns, like real pushes would
func abuseQueues(repos []*tortureRepo, from, to int) map[*tortureKnot][]pushDelivery {
	queues := map[*tortureKnot][]pushDelivery{}
	for i := from; i < to; i++ {
		for _, repo := range repos {
			queues[repo.knot] = append(queues[repo.knot], abusePushes(repo, i, i+1)...)
		}
	}
	return queues
}

func abuseQuantile(l *latencies, q float64) time.Duration {
	l.mu.Lock()
	ds := append([]time.Duration(nil), l.ds...)
	l.mu.Unlock()
	if len(ds) == 0 {
		return 0
	}
	sort.Slice(ds, func(i, j int) bool { return ds[i] < ds[j] })
	return ds[min(len(ds)-1, int(q*float64(len(ds))))]
}

func abuseRatio(n, of int64) float64 {
	if of == 0 {
		return 0
	}
	return float64(n) / float64(of)
}

// n requests from conc clients, or until ctx ends when n is 0
func (w *tortureWorld) abuseHammer(ctx context.Context, n, conc int, token func() string, body []byte, st *deliveryStats) {
	client := &http.Client{Timeout: 30 * time.Second, Transport: &http.Transport{MaxIdleConnsPerHost: conc}}
	defer client.CloseIdleConnections()
	var issued atomic.Int64
	var wg sync.WaitGroup
	for range conc {
		wg.Go(func() {
			for ctx.Err() == nil {
				if n > 0 && issued.Add(1) > int64(n) {
					return
				}
				st.attempts.Add(1)
				reply := w.post(ctx, client, token(), body)
				if ctx.Err() != nil {
					return
				}
				st.saw(reply.status)
				st.first.add(reply.elapsed)
			}
		})
	}
	wg.Wait()
}

// a webhook target that answers at once, or sits on the request for hang
type abuseHook struct {
	srv     *httptest.Server
	arrived atomic.Int64
	got     atomic.Int64
	stop    chan struct{}
	once    sync.Once

	mu        sync.Mutex
	firstSeen map[string]time.Time
}

func newAbuseHook(r *tortureRun, hang time.Duration) *abuseHook {
	h := &abuseHook{stop: make(chan struct{}), firstSeen: map[string]time.Time{}}
	h.srv = httptest.NewServer(http.HandlerFunc(func(rw http.ResponseWriter, req *http.Request) {
		h.arrived.Add(1)
		raw, _ := io.ReadAll(io.LimitReader(req.Body, 1<<20))
		if hang > 0 {
			select {
			case <-time.After(hang):
			case <-h.stop:
			case <-req.Context().Done():
			}
		}
		var p struct {
			After      string `json:"after"`
			Repository struct {
				FullName string `json:"full_name"`
			} `json:"repository"`
		}
		_ = json.Unmarshal(raw, &p)
		h.got.Add(1)
		key := p.After + "|" + p.Repository.FullName
		h.mu.Lock()
		if _, ok := h.firstSeen[key]; !ok {
			h.firstSeen[key] = time.Now()
		}
		h.mu.Unlock()
		rw.WriteHeader(http.StatusOK)
	}))
	// cleanups run last in first out, so the hung requests are let go before the server waits on them
	r.t.Cleanup(h.srv.Close)
	r.t.Cleanup(h.release)
	return h
}

func (h *abuseHook) release() { h.once.Do(func() { close(h.stop) }) }

func (h *abuseHook) seenAt(key string) (time.Time, bool) {
	h.mu.Lock()
	defer h.mu.Unlock()
	at, ok := h.firstSeen[key]
	return at, ok
}

func abuseHookKey(d pushDelivery) string {
	return d.newSha + "|" + d.repo.owner.String() + "/" + strings.ToLower(d.repo.name)
}

// straight into the db, so the per repo and per owner quotas don't get in the way of the load
func (w *tortureWorld) abuseAddHook(repo *tortureRepo, url string) {
	hook := &models.Webhook{RepoDid: repo.did, Url: url, Active: true, Events: []string{string(models.WebhookEventPush)}}
	created, err := w.s.db.AddWebhook(context.Background(), hook, 0, 0)
	if err != nil || !created {
		w.r.t.Fatalf("add webhook: created=%v err=%v", created, err)
	}
}

func abuseStripe(did syntax.DID) int {
	h := fnv.New32a()
	h.Write([]byte(did))
	return int(h.Sum32() % repoLockStripes)
}

// addRepo names repos by a counter, so skipping the counter ahead picks which stripe the did lands on
func (w *tortureWorld) abuseRepoOnStripe(k *tortureKnot, owner syntax.DID, commits, stripe int) *tortureRepo {
	for n := w.nextRepo.Load() + 1; ; n++ {
		if abuseStripe(syntax.DID(fmt.Sprintf("did:plc:torture%06d", n))) == stripe {
			w.nextRepo.Store(n - 1)
			return w.addRepo(k, owner, commits, nil)
		}
	}
}

func (w *tortureWorld) abuseNotifyInflight() float64 {
	s := w.spindle()
	if s == nil {
		return math.NaN()
	}
	return float64(s.notifyInflight.Load())
}

// hostile knots that keep every slot they can get busy with repos the spindle has never heard of
func (w *tortureWorld) abuseSybil(ctx context.Context, k *tortureKnot, repos []*tortureRepo, next *atomic.Int64, st *deliveryStats) {
	client := &http.Client{Timeout: time.Minute}
	sha := strings.Repeat("a", 40)
	for ctx.Err() == nil {
		repo := repos[int(next.Add(1))%len(repos)]
		st.attempts.Add(1)
		reply := w.post(ctx, client, w.token(k), w.notifyBody(repo, "refs/heads/main", zeroSha, sha))
		if ctx.Err() != nil {
			return
		}
		st.saw(reply.status)
		if reply.status == http.StatusServiceUnavailable {
			sleepCtx(ctx, 200*time.Millisecond)
		}
	}
}

func init() {
	// N2. a few hostile hosts whose manifest and pds answers crawl, each notifying for repos nobody
	// serves yet, while real knots flush their outboxes. the hold is shorter than the 30s knot
	// client timeout a real attacker would sit on, so slots free up more often than in production
	registerTorture("notify-sybil", func(r *tortureRun) {
		hosts := r.load("hostile_hosts", 5)
		conc := int(r.param("hostile_conc", 6))
		hold := r.duration("hostile_hold", 6*time.Second)
		perHost := int(r.param("repos_per_host", 40))
		legitKnots := int(r.param("legit_knots", 4))
		perKnot := int(r.param("repos_per_knot", 2))
		pushes := int(r.param("pushes", 12))
		budget := r.duration("legit_budget", 75*time.Second)

		w := newTortureWorld(r)
		w.maxJobs = 8
		r.gauge("notify_inflight", w.abuseNotifyInflight)
		legit := w.abuseKnots(legitKnots)
		rs := w.abuseRepos(legit, "sybillegit", perKnot, pushes, map[string]string{"ci.yaml": tortureWorkflow("sleep 20ms")})
		hostile := w.abuseKnots(hosts)
		hostileRepos := map[*tortureKnot][]*tortureRepo{}
		for i, k := range hostile {
			for j := range perHost {
				owner := syntax.DID(fmt.Sprintf("did:plc:sybilowner%d", i*100000+j))
				hostileRepos[k] = append(hostileRepos[k], w.addRepo(k, owner, 0, nil))
			}
		}
		w.boot()
		w.abuseServe(r, rs)

		half := pushes / 2
		var base deliveryStats
		start := time.Now()
		w.outboxes(context.Background(), abuseQueues(rs, 0, half), &base)
		baseline := time.Since(start)
		r.metric("baseline_flush_s", baseline.Seconds())
		r.check("baseline delivers everything", base.accepted.len() == len(rs)*half, "%d of %d accepted before any attack", base.accepted.len(), len(rs)*half)

		atkCtx, stopAtk := context.WithCancel(context.Background())
		defer stopAtk()
		var hst deliveryStats
		var atk sync.WaitGroup
		for _, k := range hostile {
			k.delay.Store(int64(hold))
			next := &atomic.Int64{}
			for range conc {
				atk.Go(func() { w.abuseSybil(atkCtx, k, hostileRepos[k], next, &hst) })
			}
		}
		want := float64(min(16, hosts*4))
		saturated := r.waitFor(3*hold+5*time.Second, func() bool { return w.abuseNotifyInflight() >= want })
		r.metric("slots_saturated", map[bool]float64{true: 1, false: 0}[saturated])

		legitCtx, cancel := context.WithTimeout(context.Background(), budget)
		var st deliveryStats
		start = time.Now()
		finished := w.outboxes(legitCtx, abuseQueues(rs, half, pushes), &st)
		attack := time.Since(start)
		cancel()
		stopAtk()
		atk.Wait()

		st.report(r, "legit_")
		hst.report(r, "hostile_")
		r.latency("legit_knot_finished", finished)
		r.metric("attack_flush_s", attack.Seconds())
		r.metric("legit_busy_ratio", abuseRatio(int64(st.seen("http_503")), st.attempts.Load()))
		want2 := len(rs) * (pushes - half)
		maxWait := abuseQuantile(&st.accepted, 1)
		if st.accepted.len() < want2 {
			// pushes that never got in waited the whole budget, accepted ones alone would read as no wait
			maxWait = max(maxWait, attack)
		}
		r.metric("legit_max_wait_s", maxWait.Seconds())
		r.note("hostile hold is %v per call and ensureRepo makes three calls to the hostile knot, production clients hold up to 30s each", hold)

		r.check("legit pushes all delivered under sybil load (N2)", st.accepted.len() == want2, "%d of %d legit pushes accepted within %v", st.accepted.len(), want2, budget)
		r.check("legit knots mostly not told busy (N2)", abuseRatio(int64(st.seen("http_503")), st.attempts.Load()) <= 0.1, "%d of %d legit attempts got 503, want at most 10%%", st.seen("http_503"), st.attempts.Load())
		r.check("legit flush time not blown up (N2)", attack <= 3*baseline+10*time.Second, "flush took %v, baseline %v, want <= 3x baseline + 10s", attack.Round(time.Millisecond), baseline.Round(time.Millisecond))
		r.check("no legit push waits more than 20s (N2)", maxWait <= 20*time.Second, "longest wait %v, want <= 20s", maxWait.Round(time.Millisecond))
	})

	// N1 and N3b. tokens that name a real knot but fail in different ways, so the spindle has to
	// look the knot up for each. the fake directory has no cache, so purges are what shows the
	// amplification, the real directory would also go cold for the real knot after every purge
	registerTorture("notify-bad-tokens", func(r *tortureRun) {
		n := r.load("requests", 300)
		conc := int(r.param("concurrency", 16))
		resolveDelay := r.duration("resolve_delay", 20*time.Millisecond)
		window := r.duration("window", 4*time.Second)

		w := newTortureWorld(r)
		ks := w.abuseKnots(1)
		rs := w.abuseRepos(ks, "badtok", 2, 2, map[string]string{"ci.yaml": tortureWorkflow("sleep 10ms")})
		w.boot()
		w.abuseServe(r, rs)
		k, repo := ks[0], rs[0]
		body := w.notifyBody(repo, "refs/heads/main", zeroSha, repo.shas[0])
		// the first push does the real work, every later one is a cheap replay
		if reply := w.post(context.Background(), http.DefaultClient, w.token(k), body); reply.status != http.StatusOK {
			r.t.Fatalf("first legit notify answered %d: %s", reply.status, reply.body)
		}

		bad, err := atcrypto.GeneratePrivateKeyP256()
		if err != nil {
			r.t.Fatal(err)
		}
		lxm := syntax.NSID(org_tangled.EventNotifyEventNSID)
		sign := func(aud string, ttl time.Duration, key atcrypto.PrivateKey) func() string {
			return func() string {
				token, err := auth.SignServiceAuth(k.did, aud, ttl, &lxm, key)
				if err != nil {
					panic(err)
				}
				return token
			}
		}
		classes := []struct {
			name  string
			token func() string
		}{
			{"forged_sig", sign(w.spindleDid(), time.Minute, bad)},
			{"wrong_aud", sign("did:web:elsewhere.example", time.Minute, k.priv)},
			{"expired", sign(w.spindleDid(), -time.Minute, k.priv)},
		}
		for _, c := range classes {
			lookups, purges := w.ids.lookups.Load(), w.ids.purges.Load()
			var st deliveryStats
			start := time.Now()
			w.abuseHammer(context.Background(), n, conc, c.token, body, &st)
			r.rate(c.name+"_requests", n, time.Since(start))
			purged := w.ids.purges.Load() - purges
			r.metric(c.name+"_lookups_per_req", float64(w.ids.lookups.Load()-lookups)/float64(n))
			r.metric(c.name+"_purges_per_req", float64(purged)/float64(n))
			st.report(r, c.name+"_")
			r.check(c.name+" tokens are refused with 403", st.seen("http_403") == n, "%d of %d answered 403", st.seen("http_403"), n)
			switch c.name {
			case "forged_sig":
				r.check("forged signatures don't purge the directory per request (N1)", float64(purged) <= 0.05*float64(n), "%d purges for %d forged requests, want <= 5%%", purged, n)
			default:
				r.check(c.name+" tokens never purge the directory", purged == 0, "%d purges", purged)
			}
		}

		// does a real knot's traffic feel the forged flood, with every lookup costing resolveDelay
		w.ids.delay.Store(int64(resolveDelay))
		probe := func(ctx context.Context, lat *latencies, notOK *atomic.Int64) {
			client := &http.Client{Timeout: 10 * time.Second}
			defer client.CloseIdleConnections()
			tick := time.NewTicker(50 * time.Millisecond)
			defer tick.Stop()
			for {
				select {
				case <-ctx.Done():
					return
				case <-tick.C:
				}
				reply := w.post(ctx, client, w.token(k), body)
				if ctx.Err() != nil {
					return
				}
				lat.add(reply.elapsed)
				if reply.status != http.StatusOK {
					notOK.Add(1)
				}
			}
		}
		var baseLat, floodLat latencies
		var baseBad, floodBad atomic.Int64
		baseCtx, cancelBase := context.WithTimeout(context.Background(), window)
		probe(baseCtx, &baseLat, &baseBad)
		cancelBase()

		floodCtx, cancelFlood := context.WithTimeout(context.Background(), window)
		var flood deliveryStats
		var wg sync.WaitGroup
		wg.Go(func() { w.abuseHammer(floodCtx, 0, conc, classes[0].token, body, &flood) })
		wg.Go(func() { probe(floodCtx, &floodLat, &floodBad) })
		wg.Wait()
		cancelFlood()
		w.ids.delay.Store(0)

		r.latency("legit_alone", &baseLat)
		r.latency("legit_under_flood", &floodLat)
		r.rate("forged_flood_requests", int(flood.attempts.Load()), window)
		r.metric("purges_during_flood", float64(w.ids.purges.Load()))
		baseP99, floodP99 := abuseQuantile(&baseLat, 0.99), abuseQuantile(&floodLat, 0.99)
		r.check("legit replays all accepted during the flood", floodBad.Load() == 0 && baseBad.Load() == 0, "%d not ok alone, %d under flood, want 0", baseBad.Load(), floodBad.Load())
		r.check("legit p99 under forged flood stays near its quiet p99 (N1)", floodP99 <= 3*baseP99+resolveDelay/2, "p99 %v quiet, %v under flood, want <= 3x quiet + %v", baseP99.Round(time.Millisecond), floodP99.Round(time.Millisecond), resolveDelay/2)

		// N3b: the knot drops an event on any 4xx but 408 and 429, so a lookup that failed has to look retryable
		w.ids.mu.Lock()
		saved := w.ids.ids[k.did]
		delete(w.ids.ids, k.did)
		w.ids.mu.Unlock()
		// the directory in front caches the doc, so it has to be evicted for the lookup to fail
		w.s.res.InvalidateIdent(context.Background(), k.did.String())
		reply := w.post(context.Background(), http.DefaultClient, w.token(k), body)
		w.ids.mu.Lock()
		w.ids.ids[k.did] = saved
		w.ids.mu.Unlock()
		w.s.res.InvalidateIdent(context.Background(), k.did.String())
		r.metric("resolver_failure_status", float64(reply.status))
		r.check("a failed did lookup is answered as retryable (N3b)", reply.status >= 500 || reply.status == http.StatusRequestTimeout || reply.status == http.StatusTooManyRequests, "answered %d, want 5xx, 408 or 429", reply.status)
		r.note("lookups count cold fetches now, a forged request costs one after its purge. the fake answers did not found where a real outage is a network error, both come out as 403 today")
	})

	// N3a. one push whose commit the knot can't serve sits at the head of a knot's outbox. the
	// knot has one delivery in flight and retries 500s, so everything behind it waits and every
	// retry fetches and fires the webhook again. the window is short, production would keep going
	// for 3 days at one try a minute
	registerTorture("notify-poison", func(r *tortureRun) {
		healthy := r.load("healthy_events", 8)
		window := r.duration("window", 40*time.Second)
		workflows := map[string]string{"ci.yaml": tortureWorkflow("sleep 20ms")}

		w := newTortureWorld(r)
		k := w.addKnot()
		poison := w.addRepo(k, "did:plc:poisonowner", 2, workflows)
		good := w.addRepo(k, "did:plc:poisonowner", healthy, workflows)
		w.boot()
		w.abuseServe(r, []*tortureRepo{poison, good})
		hook := newAbuseHook(r, 0)
		w.abuseAddHook(poison, hook.srv.URL)

		queue := []pushDelivery{{repo: poison, ref: "refs/heads/main", oldSha: zeroSha, newSha: strings.Repeat("deadbeef", 5)}}
		queue = append(queue, abusePushes(good, 0, healthy)...)

		fetches := k.fetches.Load()
		ctx, cancel := context.WithTimeout(context.Background(), window)
		var st deliveryStats
		w.knotOutbox(ctx, queue, &st)
		cancel()
		attempts := st.attempts.Load()
		r.waitFor(3*time.Second, func() bool { return hook.got.Load() >= attempts })
		spent := k.fetches.Load() - fetches
		posts := hook.got.Load()

		st.report(r, "notify_")
		r.metric("poison_attempts", float64(attempts))
		r.metric("git_fetches", float64(spent))
		r.metric("fetches_per_attempt", float64(spent)/float64(max(1, attempts)))
		r.metric("webhook_posts", float64(posts))
		r.metric("healthy_delivered", float64(st.accepted.len()))
		r.note("window %v stands in for the 3 days a knot keeps retrying a 500, attempts scale with it", window)

		r.check("events behind a refused sha still get delivered (N3a)", st.accepted.len() == healthy, "%d of %d healthy pushes accepted in %v", st.accepted.len(), healthy, window)
		r.check("a refused push isn't answered with a retryable 500 (N3a)", st.serverErrors() == 0, "%d 5xx answers other than 503, want 0", st.serverErrors())
		r.check("a refused push fires its webhook at most once (N3a, N8)", posts <= 1, "%d webhook posts for one push, want <= 1", posts)
		r.check("a refused push costs a few fetches, not one set per retry (N3a)", spent <= 10, "%d git fetches over %d attempts, want <= 10", spent, attempts)
	})

	// N7. repos whose webhooks accept the request and never answer, pushes that keep coming, and
	// healthy repos on another knot that share the 8 delivery workers and the 256 slot queue
	registerTorture("webhooks-hang", func(r *tortureRun) {
		badRepos := r.load("bad_repos", 6)
		hooksPer := int(r.param("hooks_per_repo", 4))
		pushes := int(r.param("pushes", 40))
		goodRepos := int(r.param("good_repos", 3))
		goodPushes := int(r.param("good_pushes", 30))
		gap := r.duration("good_gap", 500*time.Millisecond)
		hang := r.duration("hang", 2*time.Minute)
		settle := r.duration("settle", 45*time.Second)

		w := newTortureWorld(r)
		r.gauge("webhook_rows", func() float64 { return w.countRows("select count(*) from webhook_deliveries") })
		ks := w.abuseKnots(2)
		bad := w.addRepos(badRepos, func(int) (*tortureKnot, syntax.DID) { return ks[0], "did:plc:whbad" }, pushes, nil)
		good := w.addRepos(goodRepos, func(int) (*tortureKnot, syntax.DID) { return ks[1], "did:plc:whgood" }, goodPushes, nil)
		w.boot()
		w.abuseServe(r, append(append([]*tortureRepo{}, bad...), good...))

		hung, fast := newAbuseHook(r, hang), newAbuseHook(r, 0)
		for _, repo := range bad {
			for i := range hooksPer {
				w.abuseAddHook(repo, fmt.Sprintf("%s/hook%d", hung.srv.URL, i))
			}
		}
		for _, repo := range good {
			w.abuseAddHook(repo, fast.srv.URL)
		}
		r.metric("bad_dispatches", float64(badRepos*pushes*hooksPer))

		ctx := context.Background()
		var bst, gst deliveryStats
		var wg sync.WaitGroup
		wg.Go(func() { w.knotOutbox(ctx, abuseQueues(bad, 0, pushes)[ks[0]], &bst) })
		sent := map[string]time.Time{}
		wg.Go(func() {
			client := &http.Client{Timeout: time.Minute}
			for i := range goodPushes {
				for _, repo := range good {
					d := abusePushes(repo, i, i+1)[0]
					sent[abuseHookKey(d)] = time.Now()
					reply := w.notifyWith(ctx, client, d)
					gst.saw(reply.status)
					gst.first.add(reply.elapsed)
				}
				sleepCtx(ctx, gap)
			}
		})
		wg.Wait()
		want := len(sent)
		r.waitFor(settle, func() bool { return int(fast.got.Load()) >= want })

		var hookLat latencies
		missing := 0
		for key, at := range sent {
			seen, ok := fast.seenAt(key)
			if !ok {
				missing++
				continue
			}
			hookLat.add(seen.Sub(at))
		}
		// a delivery that never came waited the whole settle time, or the percentile only sees the lucky ones
		for range missing {
			hookLat.add(settle)
		}
		dids := make([]string, len(good))
		for i, repo := range good {
			dids[i] = "'" + repo.did.String() + "'"
		}
		saturated := w.countRows("select count(*) from webhook_deliveries where response_body = 'delivery queue saturated'")
		goodSaturated := w.countRows("select count(*) from webhook_deliveries d join webhooks h on h.id = d.webhook_id where d.response_body = 'delivery queue saturated' and h.repo_did in (" + strings.Join(dids, ",") + ")")
		hung.release()

		bst.report(r, "bad_notify_")
		gst.report(r, "good_notify_")
		r.latency("good_hook_delivery", &hookLat)
		r.metric("good_hooks_missing", float64(missing))
		r.metric("hung_requests_arrived", float64(hung.arrived.Load()))
		r.metric("saturated_rows", saturated)
		r.metric("good_saturated_rows", goodSaturated)
		r.note("saturated rows are pruned to 50 per webhook, so the count is a floor")
		hookP99 := abuseQuantile(&hookLat, 0.99)
		pushP99 := abuseQuantile(&gst.first, 0.99)

		r.check("healthy webhooks all delivered while others hang (N7)", missing == 0, "%d of %d healthy deliveries missing %v after the last push, want 0", missing, want, settle)
		r.check("healthy webhooks delivered within 10s (N7)", hookP99 <= 10*time.Second, "p99 %v, want <= 10s", hookP99.Round(time.Millisecond))
		r.check("no healthy delivery dropped as queue saturated (N7)", goodSaturated == 0, "%v healthy deliveries recorded as saturated, want 0", goodSaturated)
		r.check("a push isn't slowed by the delivery backlog (N7)", pushP99 <= 3*time.Second, "healthy notify p99 %v, want <= 3s", pushP99.Round(time.Millisecond))
	})

	// N4. one repo whose git fetch hangs holds its lock stripe, and repos whose did lands on the same
	// stripe wait behind it. the hold is shorter than the 5 minute work budget so the run ends
	registerTorture("notify-stripe-lock", func(r *tortureRun) {
		victims := int(r.param("victims", 3))
		// per git request, a fetch makes several (refs, pack, lazy trees at checkout) so one push holds much longer
		hold := r.duration("git_hold", 10*time.Second)
		budget := r.duration("victim_budget", 5*time.Second)

		w := newTortureWorld(r)
		r.gauge("notify_inflight", w.abuseNotifyInflight)
		ks := w.abuseKnots(2)
		hungKnot, okKnot := ks[0], ks[1]
		stuck := w.addRepo(hungKnot, "did:plc:stripehung", 2, nil)
		stripe := abuseStripe(stuck.did)
		var same []*tortureRepo
		for range victims {
			same = append(same, w.abuseRepoOnStripe(okKnot, "did:plc:stripeok", 2, stripe))
		}
		other := w.abuseRepoOnStripe(okKnot, "did:plc:stripeok", 2, (stripe+1)%repoLockStripes)
		late := w.abuseRepoOnStripe(okKnot, "did:plc:stripeok", 0, (stripe+2)%repoLockStripes)
		w.boot()
		w.abuseServe(r, append([]*tortureRepo{stuck, other}, same...))
		r.metric("stripe", float64(stripe))

		hungKnot.gitDelay.Store(int64(hold))
		ctx := context.Background()
		client := &http.Client{Timeout: 5 * time.Minute}
		defer client.CloseIdleConnections()
		var wg sync.WaitGroup
		var stuckReply notifyReply
		wg.Go(func() { stuckReply = w.notifyWith(ctx, client, abusePushes(stuck, 0, 1)[0]) })
		if !r.waitFor(10*time.Second, func() bool { return hungKnot.fetches.Load() > 0 }) {
			r.t.Fatal("the stuck repo never reached git")
		}
		// ground truth, so a victim that sails through can't be blamed on a wrong stripe or a lock that isn't held
		stripeHeld := func() bool {
			mu := &w.s.repoLocks[stripe]
			if mu.TryLock() {
				mu.Unlock()
				return false
			}
			return true
		}
		r.check("the hung fetch holds its stripe (setup)", r.waitFor(10*time.Second, stripeHeld), "stripe %d, lock held after waiting up to 10s: %v", stripe, stripeHeld())
		for _, repo := range same {
			if got := abuseStripe(repo.did); got != stripe {
				r.t.Fatalf("victim %s is on stripe %d, want %d", repo.did, got, stripe)
			}
		}

		var sameLat, otherLat latencies
		var notOK atomic.Int64
		probe := func(repo *tortureRepo, lat *latencies) {
			reply := w.notifyWith(ctx, client, abusePushes(repo, 0, 1)[0])
			lat.add(reply.elapsed)
			if reply.status != http.StatusOK {
				notOK.Add(1)
			}
		}
		victimTook := make([]time.Duration, len(same))
		for i, repo := range same {
			wg.Go(func() {
				start := time.Now()
				probe(repo, &sameLat)
				victimTook[i] = time.Since(start)
			})
		}
		wg.Go(func() { probe(other, &otherLat) })

		// a refresh for a stuck stripe, then a new repo that has nothing to do with it
		var lateServed time.Duration
		var lateOK bool
		wg.Go(func() {
			w.emitManifest(same[0])
			start := time.Now()
			w.emitDeclaration(late)
			w.emitManifest(late)
			lateOK = r.waitFor(3*time.Minute, func() bool { return w.servedCount([]*tortureRepo{late}) == 1 })
			lateServed = time.Since(start)
		})
		wg.Wait()

		r.latency("same_stripe_notify", &sameLat)
		r.latency("other_stripe_notify", &otherLat)
		r.metric("stuck_notify_s", stuckReply.elapsed.Seconds())
		for i, d := range victimTook {
			r.metric(fmt.Sprintf("victim%d_s", i), d.Seconds())
		}
		r.metric("late_repo_ingest_s", lateServed.Seconds())
		r.note("git_hold %v is per git request, stuck_notify_s is how long the stripe really stayed held, production allows up to the 5 minute work budget", hold)

		r.check("the stuck repo's own push finishes", stuckReply.status == http.StatusOK, "answered %d: %s", stuckReply.status, stuckReply.body)
		r.check("all victim notifies answered ok", notOK.Load() == 0, "%d victim notifies not answered ok, want 0", notOK.Load())
		r.check("a repo on another stripe isn't held up", abuseQuantile(&otherLat, 1) <= budget, "took %v, want <= %v", abuseQuantile(&otherLat, 1).Round(time.Millisecond), budget)
		r.check("a stuck repo delays only itself, same stripe notifies (N4)", abuseQuantile(&sameLat, 1) <= budget, "slowest same stripe notify took %v, want <= %v", abuseQuantile(&sameLat, 1).Round(time.Millisecond), budget)
		r.check("an unrelated repo is ingested while a stripe is held (N4)", lateOK && lateServed <= 10*time.Second, "served=%v after %v, want served within 10s", lateOK, lateServed.Round(time.Millisecond))
	})
}
