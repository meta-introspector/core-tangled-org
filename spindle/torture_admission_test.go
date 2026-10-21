//go:build torture

package spindle

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"hash/fnv"
	"io"
	"io/fs"
	"net"
	"net/http"
	"os"
	"path/filepath"
	"slices"
	"strings"
	"sync"
	"sync/atomic"
	"time"

	"github.com/bluesky-social/indigo/atproto/atcrypto"
	"github.com/bluesky-social/indigo/atproto/auth"
	"github.com/bluesky-social/indigo/atproto/identity"
	"github.com/bluesky-social/indigo/atproto/syntax"

	"tangled.org/core/api/org_tangled"
	"tangled.org/core/api/tangled"
	"tangled.org/core/repoident"
	"tangled.org/core/repoverify"
	"tangled.org/core/spindle/config"
	"tangled.org/core/spindle/db"
	"tangled.org/core/spindle/models"
	"tangled.org/core/spindle/quota"
	"tangled.org/core/sqlite"
)

// a did with a real signing key, like a user signing service auth
type admUser struct {
	did  syntax.DID
	priv atcrypto.PrivateKey
}

// call it after addRepo, which overwrites the owner's directory entry
func (w *tortureWorld) admAddUser(did syntax.DID, pds *tortureKnot) *admUser {
	priv, err := atcrypto.GeneratePrivateKeyP256()
	if err != nil {
		w.r.t.Fatal(err)
	}
	pub, err := priv.PublicKey()
	if err != nil {
		w.r.t.Fatal(err)
	}
	id := identity.Identity{
		DID:  did,
		Keys: map[string]identity.VerificationMethod{"atproto": {Type: "Multikey", PublicKeyMultibase: pub.Multibase()}},
	}
	if pds != nil {
		id.Services = map[string]identity.ServiceEndpoint{
			"atproto_pds": {Type: "AtprotoPersonalDataServer", URL: pds.url()},
		}
	}
	w.ids.put(id)
	return &admUser{did: did, priv: priv}
}

func (w *tortureWorld) admToken(u *admUser, nsid string) string {
	lxm := syntax.NSID(nsid)
	token, err := auth.SignServiceAuth(u.did, w.spindleDid(), time.Minute, &lxm, u.priv)
	if err != nil {
		panic(err)
	}
	return token
}

// an xrpc call on the httptest router, a length over 0 is sent as content-length
func (w *tortureWorld) admCall(ctx context.Context, client *http.Client, method, nsid, query, token string, body io.Reader, length int64) notifyReply {
	start := time.Now()
	target := w.api.URL + "/xrpc/" + nsid
	if query != "" {
		target += "?" + query
	}
	req, err := http.NewRequestWithContext(ctx, method, target, body)
	if err != nil {
		panic(err)
	}
	if length > 0 {
		req.ContentLength = length
	}
	if body != nil {
		req.Header.Set("Content-Type", "application/json")
	}
	if token != "" {
		req.Header.Set("Authorization", "Bearer "+token)
	}
	resp, err := client.Do(req)
	if err != nil {
		return notifyReply{status: -1, body: err.Error(), elapsed: time.Since(start)}
	}
	defer resp.Body.Close()
	raw, _ := io.ReadAll(io.LimitReader(resp.Body, 64<<20))
	return notifyReply{status: resp.StatusCode, body: string(raw), elapsed: time.Since(start)}
}

// the http.Server the way server.go builds it (no timeouts, no limits) on a real
// port, so a fix in server.go has to be mirrored here to show up
func (w *tortureWorld) admServe() string {
	srv := &http.Server{Handler: w.s.Router()}
	ln, err := net.Listen("tcp", "127.0.0.1:0")
	if err != nil {
		w.r.t.Fatal(err)
	}
	go srv.Serve(ln)
	w.r.t.Cleanup(func() { srv.Close() })
	return ln.Addr().String()
}

// a body of n filler bytes that never sits in memory on our side
type admFill struct {
	left int64
	sent *atomic.Int64
}

func (f *admFill) Read(p []byte) (int, error) {
	if f.left <= 0 {
		return 0, io.EOF
	}
	n := int(min(int64(len(p)), f.left))
	for i := range p[:n] {
		p[i] = 'a'
	}
	f.left -= int64(n)
	f.sent.Add(int64(n))
	return n, nil
}

func admPercentile(l *latencies, q float64) time.Duration {
	l.mu.Lock()
	ds := slices.Clone(l.ds)
	l.mu.Unlock()
	if len(ds) == 0 {
		return 0
	}
	slices.Sort(ds)
	return ds[min(len(ds)-1, int(q*float64(len(ds))))]
}

// the run's own rss gauge only ticks every 250ms, a burst can come and go between ticks
func admWatchRSS(r *tortureRun) (stop func() float64) {
	quit := make(chan struct{})
	done := make(chan struct{})
	var top atomic.Int64
	go func() {
		defer close(done)
		tick := time.NewTicker(25 * time.Millisecond)
		defer tick.Stop()
		for {
			if v := int64(r.gaugeValue("rss_mb")); v > top.Load() {
				top.Store(v)
			}
			select {
			case <-quit:
				return
			case <-tick.C:
			}
		}
	}()
	return func() float64 {
		close(quit)
		<-done
		return float64(top.Load())
	}
}

func admDirStats(root string) (entries int, mb float64) {
	if list, err := os.ReadDir(root); err == nil {
		entries = len(list)
	}
	var total int64
	filepath.WalkDir(root, func(_ string, d fs.DirEntry, err error) error {
		if err != nil || d.IsDir() {
			return nil
		}
		if fi, err := d.Info(); err == nil {
			total += fi.Size()
		}
		return nil
	})
	return entries, float64(total) / (1 << 20)
}

// commits from..to of a repo as pushes to main, in history order
func admPushes(repo *tortureRepo, from, to int) []pushDelivery {
	old := zeroSha
	if from > 0 {
		old = repo.shas[from-1]
	}
	var out []pushDelivery
	for _, sha := range repo.shas[from:to] {
		out = append(out, pushDelivery{repo: repo, ref: "refs/heads/main", oldSha: old, newSha: sha})
		old = sha
	}
	return out
}

// the real store behind a pointer set after boot, because the manager has to
// exist before the db does. it counts what the manager's polling costs
type admQuotaStore struct {
	qs        atomic.Pointer[db.QuotaStore]
	reserves  atomic.Int64
	reserveNs atomic.Int64
	denied    atomic.Int64
}

func (s *admQuotaStore) Reserve(ctx context.Context, req quota.ReserveRequest) (quota.Reservation, error) {
	start := time.Now()
	res, err := s.qs.Load().Reserve(ctx, req)
	s.reserves.Add(1)
	s.reserveNs.Add(int64(time.Since(start)))
	if err == nil && !res.Allowed {
		s.denied.Add(1)
	}
	return res, err
}

func (s *admQuotaStore) BeginCommit(ctx context.Context, id string) error {
	return s.qs.Load().BeginCommit(ctx, id)
}

func (s *admQuotaStore) Commit(ctx context.Context, id string) error {
	return s.qs.Load().Commit(ctx, id)
}

func (s *admQuotaStore) Release(ctx context.Context, id string) error {
	return s.qs.Load().Release(ctx, id)
}

type admQuotaObserver struct {
	depth atomic.Int64
}

func (o *admQuotaObserver) RecordDecision(kind, resource string, allowed, temporary bool, reason string) {
}

func (o *admQuotaObserver) SetWaitDepth(kind string, depth int64) {
	if kind == string(quota.KindWorkflow) {
		o.depth.Store(depth)
	}
}

func (o *admQuotaObserver) RecordWait(kind, resource string, duration time.Duration) {}

func init() {
	// connections that never finish their headers or their body, on a real listener
	// that has no timeouts. a legit request has to keep getting through meanwhile
	registerTorture("http-slowloris", func(r *tortureRun) {
		conns := r.load("conns", 600)
		hold := r.duration("hold", 25*time.Second)
		drip := r.duration("drip", time.Second)

		w := newTortureWorld(r)
		w.maxJobs = 2
		user := w.admAddUser("did:plc:slowuser", nil)
		w.boot()
		addr := w.admServe()
		baseGoroutines := r.gaugeValue("goroutines")
		baseFds := r.gaugeValue("fds")
		token := w.admToken(user, org_tangled.SecretAddSecretNSID)

		var headerOpen, bodyOpen, headerCut, bodyCut atomic.Int64
		var headerCutAfter, bodyCutAfter latencies
		stop := make(chan struct{})
		var attackers sync.WaitGroup
		for i := range conns {
			attackers.Go(func() {
				c, err := net.DialTimeout("tcp", addr, 5*time.Second)
				if err != nil {
					r.count("dial", 1)
					return
				}
				defer c.Close()
				body := i%2 == 1
				opening := "GET /_health HTTP/1.1\r\nHost: spindle\r\n"
				next := "X-a: b\r\n"
				if body {
					bodyOpen.Add(1)
					opening = fmt.Sprintf("POST /xrpc/%s HTTP/1.1\r\nHost: spindle\r\nAuthorization: Bearer %s\r\nContent-Type: application/json\r\nContent-Length: 1000000\r\n\r\n{\"repo\":\"", org_tangled.SecretAddSecretNSID, token)
					next = "a"
				} else {
					headerOpen.Add(1)
				}
				start := time.Now()
				if _, err := c.Write([]byte(opening)); err != nil {
					return
				}
				tick := time.NewTicker(drip)
				defer tick.Stop()
				buf := make([]byte, 1)
				for {
					select {
					case <-stop:
						return
					case <-tick.C:
					}
					c.SetWriteDeadline(time.Now().Add(time.Second))
					if _, err := c.Write([]byte(next)); err == nil {
						c.SetReadDeadline(time.Now().Add(time.Millisecond))
						n, rerr := c.Read(buf)
						var ne net.Error
						if n == 0 && errors.As(rerr, &ne) && ne.Timeout() {
							continue
						}
					}
					// the server answered or hung up on us
					if body {
						bodyCut.Add(1)
						bodyCutAfter.since(start)
					} else {
						headerCut.Add(1)
						headerCutAfter.since(start)
					}
					return
				}
			})
		}

		var legit latencies
		var legitFailed atomic.Int64
		probing := make(chan struct{})
		go func() {
			defer close(probing)
			tick := time.NewTicker(250 * time.Millisecond)
			defer tick.Stop()
			for {
				select {
				case <-stop:
					return
				case <-tick.C:
				}
				client := &http.Client{Timeout: 3 * time.Second, Transport: &http.Transport{DisableKeepAlives: true}}
				start := time.Now()
				resp, err := client.Get("http://" + addr + "/_health")
				if err != nil {
					legitFailed.Add(1)
					continue
				}
				io.Copy(io.Discard, resp.Body)
				resp.Body.Close()
				if resp.StatusCode != http.StatusOK {
					legitFailed.Add(1)
					continue
				}
				legit.since(start)
			}
		}()

		time.Sleep(hold)
		r.metric("fds_during", r.gaugeValue("fds"))
		r.metric("goroutines_during", r.gaugeValue("goroutines"))
		close(stop)
		attackers.Wait()
		<-probing

		r.metric("header_conns", float64(headerOpen.Load()))
		r.metric("body_conns", float64(bodyOpen.Load()))
		r.metric("header_cut_by_server", float64(headerCut.Load()))
		r.metric("body_cut_by_server", float64(bodyCut.Load()))
		r.latency("header_cut_after", &headerCutAfter)
		r.latency("body_cut_after", &bodyCutAfter)
		r.latency("legit_health", &legit)
		r.metric("legit_failed", float64(legitFailed.Load()))

		r.check("conns that never finish their headers get dropped (A1)", headerCut.Load() == headerOpen.Load(), "%d of %d header-dripping conns cut by the server within %v, want all", headerCut.Load(), headerOpen.Load(), hold)
		r.check("conns that never finish their body get dropped (A1)", bodyCut.Load() == bodyOpen.Load(), "%d of %d body-dripping conns cut by the server within %v, want all", bodyCut.Load(), bodyOpen.Load(), hold)
		r.check("legit requests keep getting through", legitFailed.Load() == 0, "%d health probes failed or timed out, want 0", legitFailed.Load())
		r.settles("goroutines", baseGoroutines+50, 30*time.Second)
		r.settles("fds", baseFds+30, 30*time.Second)
	})

	// huge json bodies to endpoints any signed-in did can reach. addSecret decodes
	// before it checks who you are. the real attack is gigabytes, the default is
	// small so a failing run doesn't take the box down
	registerTorture("big-bodies", func(r *tortureRun) {
		clients := r.load("clients_per_endpoint", 1)
		sizeMB := int64(r.param("body_mb", 64))

		w := newTortureWorld(r)
		w.maxJobs = 2
		user := w.admAddUser("did:plc:bigbody", nil)
		w.boot()

		targets := []struct{ nsid, head string }{
			{org_tangled.SecretAddSecretNSID, `{"repo":"did:plc:x","key":"k","value":"`},
			{org_tangled.SecretRemoveSecretNSID, `{"repo":"did:plc:x","key":"`},
			{org_tangled.TempWebhookCreateWebhookNSID, `{"repoDid":"did:plc:x","url":"`},
			{org_tangled.TempServerRedeemInviteCodeNSID, `{"code":"`},
		}
		const tail = `"}`
		baseRSS := r.gaugeValue("rss_mb")
		peak := admWatchRSS(r)

		var sent atomic.Int64
		var requests atomic.Int64
		client := &http.Client{Timeout: 3 * time.Minute}
		start := time.Now()
		var wg sync.WaitGroup
		for _, tg := range targets {
			for range clients {
				wg.Go(func() {
					fill := &admFill{left: sizeMB << 20, sent: &sent}
					body := io.MultiReader(strings.NewReader(tg.head), fill, strings.NewReader(tail))
					length := int64(len(tg.head)) + sizeMB<<20 + int64(len(tail))
					reply := w.admCall(context.Background(), client, http.MethodPost, tg.nsid, "", w.admToken(user, tg.nsid), body, length)
					requests.Add(1)
					r.count(statusKind(reply.status), 1)
				})
			}
		}
		wg.Wait()
		took := time.Since(start)
		growth := peak() - baseRSS
		sentMB := float64(sent.Load()) / (1 << 20)

		r.metric("requests", float64(requests.Load()))
		r.metric("sent_mb", sentMB)
		r.metric("rss_growth_mb", growth)
		r.rate("sent_mb", int(sentMB), took)
		perRequestMB := sentMB / float64(max(1, requests.Load()))
		r.check("the server stops reading an oversized body early (A1)", perRequestMB <= 8, "%.1f MiB read per request out of %d MiB offered, want at most 8", perRequestMB, sizeMB)
		r.check("rss stays flat under huge bodies (A1)", growth <= 64, "rss grew %.0f MiB for %.0f MiB sent, want at most 64", growth, sentMB)
	})

	// many owners at a tight per-owner workflow limit so most workflows wait in the
	// quota manager, whose 50ms tick calls Reserve (a write tx) for every waiting
	// owner. real quota.Manager and db.QuotaStore, the fake engine only holds slots
	registerTorture("quota-churn", func(r *tortureRun) {
		owners := r.load("owners", 40)
		queued := int(r.param("queued", 2))
		limit := int64(r.param("limit", 1))
		hold := r.duration("hold", 20*time.Second)
		window := r.duration("window", 4*time.Second)

		obs := &admQuotaObserver{}
		store := &admQuotaStore{}
		qm := quota.NewManager(store, 50*time.Millisecond, obs)
		r.t.Cleanup(qm.Close)

		w := newTortureWorld(r)
		w.qm = qm
		w.maxJobs = owners*queued + 8
		r.gauge("quota_waiters", func() float64 { return float64(obs.depth.Load()) })
		r.gauge("quota_reservations", func() float64 { return w.countRows("select count(*) from quota_reservations") })

		flow := map[string]string{"ci.yaml": tortureWorkflow("sleep " + hold.String())}
		knot := w.addKnot()
		repos := w.addRepos(owners, func(i int) (*tortureKnot, syntax.DID) { return knot, ownerFor(i, 1) }, 2*queued, flow)
		fresh := w.addRepos(1, func(int) (*tortureKnot, syntax.DID) { return knot, "did:plc:fresh" }, 1, flow)
		w.boot()
		if !w.seed(append(slices.Clone(repos), fresh...), 3*time.Minute) {
			r.t.Fatalf("only %d of %d repos served", w.servedCount(repos), len(repos))
		}
		defaults := quota.Defaults{quota.ScopeUser: quota.Resources{quota.ResourceWorkflows: limit}}
		store.qs.Store(db.NewQuotaStore(w.s.db, defaults))
		ctx := context.Background()

		if _, err := w.s.db.Exec(`create table if not exists torture_probe (n integer)`); err != nil {
			r.t.Fatal(err)
		}
		var probe latencies
		var probeErrors atomic.Int64
		probeStop := make(chan struct{})
		var probing sync.WaitGroup
		probing.Go(func() {
			tick := time.NewTicker(100 * time.Millisecond)
			defer tick.Stop()
			for i := 0; ; i++ {
				select {
				case <-probeStop:
					return
				case <-tick.C:
				}
				start := time.Now()
				if _, err := w.s.db.Exec(`insert into torture_probe (n) values (?)`, i); err != nil {
					probeErrors.Add(1)
					continue
				}
				probe.since(start)
			}
		})

		var ds []pushDelivery
		for _, repo := range repos {
			ds = append(ds, admPushes(repo, 0, queued)...)
		}
		var st deliveryStats
		loadStart := time.Now()
		w.flood(ctx, ds, 32, 20, &st)
		r.metric("enqueue_s", time.Since(loadStart).Seconds())
		st.report(r, "notify_")

		want := int64(owners) * (int64(queued) - limit)
		formed := r.waitFor(60*time.Second, func() bool { return obs.depth.Load() >= want*9/10 })
		r.check("waiters reach the quota queue (setup)", formed, "queue depth %d, want at least 90%% of %d", obs.depth.Load(), want)

		// nothing is released inside this window, so any db work is polling
		r0, ns0, d0 := store.reserves.Load(), store.reserveNs.Load(), store.denied.Load()
		t0 := time.Now()
		time.Sleep(window / 2)
		freshAt := time.Now()
		freshReply := w.notifyWith(ctx, http.DefaultClient, admPushes(fresh[0], 0, 1)[0])
		freshStarted := r.waitFor(30*time.Second, func() bool { return slices.Contains(w.eng.startOrder(), "did:plc:fresh") })
		freshTook := time.Since(freshAt)
		if rest := window - time.Since(t0); rest > 0 {
			time.Sleep(rest)
		}
		secs := time.Since(t0).Seconds()
		reserves := store.reserves.Load() - r0
		close(probeStop)
		probing.Wait()

		r.metric("reserve_per_s", float64(reserves)/secs)
		r.metric("reserve_denied_per_s", float64(store.denied.Load()-d0)/secs)
		if reserves > 0 {
			r.metric("reserve_avg_ms", float64(store.reserveNs.Load()-ns0)/float64(reserves)/1e6)
		}
		r.metric("fresh_owner_start_ms", float64(freshTook.Milliseconds()))
		r.metric("fresh_notify_ms", float64(freshReply.elapsed.Milliseconds()))
		r.metric("probe_errors", float64(probeErrors.Load()))
		r.latency("probe_write", &probe)

		perOwner := float64(reserves) / secs / float64(owners)
		r.check("idle waiters don't poll the db (A7)", perOwner <= 1, "%.1f Reserve write txs per waiting owner per second while nothing was released, want at most 1", perOwner)
		r.check("unrelated writes aren't starved by the quota tick (A7)", admPercentile(&probe, 0.99) <= 250*time.Millisecond && probeErrors.Load() == 0, "probe insert p99 %v and %d failed, want p99 at most 250ms and 0 failed", admPercentile(&probe, 0.99), probeErrors.Load())
		r.check("an unrelated owner with quota starts without waiting on the queue (A7)", freshStarted && freshTook < 3*time.Second, "started=%v after %v with %d waiters queued, want started within 3s", freshStarted, freshTook, obs.depth.Load())

		drained := w.drained(5 * time.Minute)
		r.check("queue drains", drained, "%v jobs queued and %d workflows running, want 0 and 0", w.countRows("select count(*) from jobs"), w.eng.running.Load())
		leaked := r.waitFor(10*time.Second, func() bool { return w.countRows("select count(*) from quota_reservations") == 0 })
		r.check("no reservations leaked after the run (A7)", leaked, "%v quota_reservations rows left, want 0", w.countRows("select count(*) from quota_reservations"))
		r.settles("quota_waiters", 0, 30*time.Second)

		// second batch, then stop while workflows hold reservations
		half := repos[:max(1, owners/2)]
		var ds2 []pushDelivery
		for _, repo := range half {
			ds2 = append(ds2, admPushes(repo, queued, 2*queued)...)
		}
		var st2 deliveryStats
		w.flood(ctx, ds2, 32, 20, &st2)
		holding := r.waitFor(30*time.Second, func() bool {
			return w.countRows("select count(*) from quota_reservations") > 0 && obs.depth.Load() > 0
		})
		r.note("stopped with reservations held and waiters queued: %v", holding)
		w.stop()

		raw, err := sqlite.Open(w.dbPath())
		if err != nil {
			r.t.Fatal(err)
		}
		var left int
		if err := raw.QueryRow(`select count(*) from quota_reservations`).Scan(&left); err != nil {
			r.t.Fatal(err)
		}
		raw.Close()
		r.metric("reservations_after_clean_stop", float64(left))
		r.check("a clean stop leaves no reservations (A7)", left == 0, "%d quota_reservations rows after stopping mid-run, want 0", left)

		// a crash leaves active rows behind, only Recover (run by server.go's Run, not by Start) clears them
		d, err := db.Make(ctx, w.dbPath())
		if err != nil {
			r.t.Fatal(err)
		}
		qs := db.NewQuotaStore(d, nil)
		leaks := owners * queued
		for i := range leaks {
			id := fmt.Sprintf("crash-%d", i)
			if _, err := qs.Reserve(ctx, quota.ReserveRequest{
				ID:        id,
				Kind:      quota.KindWorkflow,
				Key:       id,
				Identity:  quota.Identity{OwnerDID: ownerFor(i, 1).String(), RepoDID: "did:plc:crashrepo"},
				Resources: quota.Resources{quota.ResourceWorkflows: 1},
			}); err != nil {
				r.t.Fatal(err)
			}
		}
		recoverStart := time.Now()
		recoverErr := qs.Recover(ctx, nil)
		r.metric("recover_ms", float64(time.Since(recoverStart).Milliseconds()))
		var after int
		if err := d.QueryRow(`select count(*) from quota_reservations`).Scan(&after); err != nil {
			r.t.Fatal(err)
		}
		d.Close()
		r.check("recover clears what a crash leaves (A7)", recoverErr == nil && after == 0, "err=%v and %d of %d crash reservations still there, want no error and 0", recoverErr, after, leaks)
	})

	// anonymous callers on the two public endpoints that do real work. describe
	// clones a source repo of the caller's choosing, the legacy list takes any limit.
	// the source repos are small, the real attack is a repo with a multi-gb workflow file
	registerTorture("describe-abuse", func(r *tortureRun) {
		sources := r.load("source_repos", 24)
		concurrency := int(r.param("concurrency", 24))
		workflowKB := int(r.param("workflow_kb", 1024))
		stall := r.duration("git_stall", 2*time.Second)
		pipelines := r.load("pipelines", 20000)
		hugeLimit := int(r.param("huge_limit", 20000000))
		limitClients := int(r.param("limit_clients", 2))

		w := newTortureWorld(r)
		w.maxJobs = 2
		home := w.addKnot()
		evil := w.addKnot()
		target := w.addRepos(1, func(int) (*tortureKnot, syntax.DID) { return home, "did:plc:homeowner" }, 0, nil)
		big := tortureWorkflow("sleep 1s") + strings.Repeat("# "+strings.Repeat("p", 1022)+"\n", workflowKB)
		sourceRepos := w.addRepos(sources, func(int) (*tortureKnot, syntax.DID) { return evil, "did:plc:sourceowner" }, 1, map[string]string{"ci.yaml": big})
		w.boot()
		if !w.seed(target, time.Minute) {
			r.t.Fatal("the target repo never got served")
		}
		// tortureKnot has no describeRepo route, so verify would answer noRoute and
		// the git path never runs. this answers like a knot that owns the repo
		w.s.verify = func(_ context.Context, repoDid repoident.RepoDid) (repoverify.Result, error) {
			for _, src := range sourceRepos {
				if src.did.String() != repoDid.String() {
					continue
				}
				knotURL, err := repoident.ParseKnotURL(evil.url(), repoident.AllowHTTP)
				if err != nil {
					return repoverify.Result{}, err
				}
				return repoverify.Owned(repoDid, knotURL, repoverify.Ownership{OwnerDid: repoident.OwnerDid(src.owner), Rkey: syntax.RecordKey(strings.ToLower(src.name))}), nil
			}
			return repoverify.Result{}, errors.New("no such source repo")
		}
		ctx := context.Background()
		client := &http.Client{Timeout: 2 * time.Minute}

		var next atomic.Int64
		var fill sync.WaitGroup
		for range 8 {
			fill.Go(func() {
				for {
					i := int(next.Add(1)) - 1
					if i >= pipelines {
						return
					}
					sha := fmt.Sprintf("%040d", i)
					err := w.s.db.CreatePipeline(&models.PipelineRecord{
						ID:        models.PipelineId(fmt.Sprintf("torture%08d", i)),
						RepoDID:   target[0].did.String(),
						Commit:    sha,
						CreatedAt: "2026-01-01T00:00:00Z",
						Trigger:   models.PipelineTrigger{Kind: "push", Push: &models.PipelinePushTrigger{Ref: "refs/heads/main", NewCommit: sha, OldCommit: zeroSha}},
					})
					if err != nil {
						r.count("seed_pipeline", 1)
					}
				}
			})
		}
		fill.Wait()

		// legacy list, a normal page first so there is a cost to compare against
		repoQuery := "repo=" + target[0].did.String()
		var page latencies
		for range 5 {
			page.add(w.admCall(ctx, client, http.MethodGet, tangled.CiQueryPipelinesNSID, repoQuery, "", nil, 0).elapsed)
		}
		r.latency("legacy_page", &page)

		baseRSS := r.gaugeValue("rss_mb")
		peak := admWatchRSS(r)
		var biggest atomic.Int64
		var listing sync.WaitGroup
		for range limitClients {
			listing.Go(func() {
				reply := w.admCall(ctx, client, http.MethodGet, tangled.CiQueryPipelinesNSID, fmt.Sprintf("%s&limit=%d", repoQuery, hugeLimit), "", nil, 0)
				r.count(statusKind(reply.status), 1)
				var out struct {
					Pipelines []json.RawMessage `json:"pipelines"`
				}
				if json.Unmarshal([]byte(reply.body), &out) == nil {
					for n := int64(len(out.Pipelines)); n > biggest.Load(); {
						biggest.Store(n)
					}
				}
			})
		}
		listing.Wait()
		listGrowth := peak() - baseRSS
		r.metric("legacy_huge_limit_rss_growth_mb", listGrowth)
		r.metric("legacy_huge_limit_items", float64(biggest.Load()))
		r.check("the legacy list caps its page size (A6)", biggest.Load() <= 250, "limit=%d returned %d pipelines, want at most 250", hugeLimit, biggest.Load())
		r.check("a huge limit doesn't balloon memory (A6)", listGrowth <= 64, "rss grew %.0f MiB for limit=%d over %d pipelines, want at most 64", listGrowth, hugeLimit, pipelines)

		// anonymous describe with a source repo nobody admitted
		evil.gitDelay.Store(int64(stall))
		var ok atomic.Int64
		var lat latencies
		work := make(chan *tortureRepo)
		var describing sync.WaitGroup
		for range concurrency {
			describing.Go(func() {
				for src := range work {
					query := fmt.Sprintf("repo=%s&sha=%s&sourceRepo=%s", target[0].did, src.shas[0], src.did)
					reply := w.admCall(ctx, client, http.MethodGet, tangled.CiDescribeWorkflowDefinitionNSID, query, "", nil, 0)
					lat.add(reply.elapsed)
					r.count("describe_"+statusKind(reply.status), 1)
					if reply.status == http.StatusOK {
						ok.Add(1)
					}
				}
			})
		}
		go func() {
			for _, src := range sourceRepos {
				work <- src
			}
			close(work)
		}()
		time.Sleep(time.Second)
		fetchesAt1s := evil.fetches.Load()
		describing.Wait()

		repoDir := filepath.Join(w.dir, "repos")
		_, repoMB := admDirStats(repoDir)
		checkouts := 0
		for _, src := range sourceRepos {
			if _, err := os.Stat(filepath.Join(repoDir, src.did.String())); err == nil {
				checkouts++
			}
		}
		r.latency("describe", &lat)
		r.metric("describe_ok", float64(ok.Load()))
		r.metric("git_fetches_at_1s", float64(fetchesAt1s))
		r.metric("git_fetches_total", float64(evil.fetches.Load()))
		r.metric("source_checkouts_left", float64(checkouts))
		r.metric("repo_dir_mb", repoMB)
		if ok.Load() == 0 {
			r.note("no describe call answered 200, so the fake source repos may not pass verify and A4 was not really exercised")
		}
		r.check("anonymous git fan-out is capped (A4)", fetchesAt1s <= 8, "%d git fetches in flight after 1s from anonymous callers, want at most 8", fetchesAt1s)
		r.check("describe leaves no checkout for a source repo nobody admitted (A4)", checkouts == 0, "%d of %d source repos got a checkout under RepoDir, want 0", checkouts, sources)
	})

	// restart with a long ban list, most bans for dids that own nothing. resumeWipes
	// runs before the job workers start, so the first workflow after boot waits on it
	registerTorture("ban-restart", func(r *tortureRun) {
		bans := r.load("bans", 5000)

		w := newTortureWorld(r)
		w.maxJobs = 2
		knot := w.addKnot()
		repo := w.addRepo(knot, "did:plc:banowner", 3, map[string]string{"ci.yaml": tortureWorkflow("sleep 10ms")})
		w.boot()
		if !w.seed([]*tortureRepo{repo}, time.Minute) {
			r.t.Fatal("repo never got served")
		}
		ctx := context.Background()
		pushes := pushesOf(repo, 3)

		w.notifyWith(ctx, http.DefaultClient, pushes[0])
		if !r.waitFor(30*time.Second, func() bool { return w.eng.started.Load() >= 1 }) {
			r.t.Fatal("the first workflow never started")
		}

		// boot, then push at once and time how long the first workflow takes to start
		restart := func(i int) time.Duration {
			before := w.eng.started.Load()
			start := time.Now()
			w.boot()
			reply := w.notifyWith(ctx, http.DefaultClient, pushes[i])
			if reply.status != http.StatusOK {
				r.note("push %d after restart answered %d: %s", i, reply.status, reply.body)
			}
			if !r.waitFor(5*time.Minute, func() bool { return w.eng.started.Load() > before }) {
				r.note("no workflow started within 5m of restart %d", i)
			}
			return time.Since(start)
		}

		w.stop()
		quiet := restart(1)
		w.stop()

		d, err := db.Make(ctx, w.dbPath())
		if err != nil {
			r.t.Fatal(err)
		}
		for i := range bans {
			if err := d.PutBan(db.BanEntry{SubjectDid: syntax.DID(fmt.Sprintf("did:plc:banned%06d", i))}); err != nil {
				r.t.Fatal(err)
			}
		}
		d.Close()
		banned := restart(2)

		r.metric("restart_no_bans_s", quiet.Seconds())
		r.metric("restart_with_bans_s", banned.Seconds())
		r.check("a restart doesn't wait on the ban list (A10)", banned <= quiet+10*time.Second, "first workflow after boot took %v with %d bans and %v without, want at most 10s more", banned, bans, quiet)
	})

	// what a ban or an allow-list removal does and doesn't cut off. the ban check is
	// a plain invariant, the allow-list part is a policy question so it only notes
	registerTorture("ban-allowlist-semantics", func(r *tortureRun) {
		w := newTortureWorld(r)
		w.maxJobs = 2
		w.admission = config.AdmissionClosed
		knot := w.addKnot()
		alice := syntax.DID("did:plc:alice")
		bob := syntax.DID("did:plc:bob")
		repo := w.addRepo(knot, alice, 2, map[string]string{"ci.yaml": tortureWorkflow("sleep 10ms")})
		knot.put(repo.did, org_tangled.GraphCollaboratorNSID, bob.String(), map[string]string{"createdAt": "2026-01-01T00:00:00Z"})
		admin := w.admAddUser(testOwner, nil)
		bobUser := w.admAddUser(bob, nil)
		aliceUser := w.admAddUser(alice, knot)

		ctx := context.Background()
		// before boot, so jetstream is told to watch alice
		d, err := db.Make(ctx, w.dbPath())
		if err != nil {
			r.t.Fatal(err)
		}
		if err := db.AddToAllowlist(d, alice); err != nil {
			r.t.Fatal(err)
		}
		d.Close()
		w.boot()
		if !w.seed([]*tortureRepo{repo}, time.Minute) {
			r.t.Fatal("alice's repo never got served")
		}

		list := func(u *admUser) int {
			token := w.admToken(u, org_tangled.SecretListSecretsNSID)
			return w.admCall(ctx, http.DefaultClient, http.MethodGet, org_tangled.SecretListSecretsNSID, "repo="+repo.did.String(), token, nil, 0).status
		}
		before := list(bobUser)
		r.check("a collaborator can list secrets before the ban (setup)", before == http.StatusOK, "status %d", before)
		if err := w.s.db.PutBan(db.BanEntry{SubjectDid: bob}); err != nil {
			r.t.Fatal(err)
		}
		after := list(bobUser)
		r.metric("banned_collaborator_status", float64(after))
		r.check("a banned collaborator is cut off (A11)", after != http.StatusOK, "status %d for a banned did on a repo it collaborates on, want anything but 200", after)

		pushes := pushesOf(repo, 2)
		w.notifyWith(ctx, http.DefaultClient, pushes[0])
		if !r.waitFor(30*time.Second, func() bool { return w.eng.started.Load() >= 1 }) {
			r.note("alice's first push never started a workflow, the rest of this scenario says little")
		}
		removeBody := `{"did":"` + alice.String() + `"}`
		removed := w.admCall(ctx, http.DefaultClient, http.MethodPost, org_tangled.TempSpindleAllowListRemoveNSID, "", w.admToken(admin, org_tangled.TempSpindleAllowListRemoveNSID), strings.NewReader(removeBody), int64(len(removeBody)))
		r.note("allow-list remove answered %d", removed.status)
		started := w.eng.started.Load()
		reply := w.notifyWith(ctx, http.DefaultClient, pushes[1])
		ran := r.waitFor(5*time.Second, func() bool { return w.eng.started.Load() > started })
		r.note("A11 policy: after removing alice from the allow-list a new push answered %d and ran=%v", reply.status, ran)
		r.note("A11 policy: after removal alice listing secrets on her enrolled repo answered %d", list(aliceUser))
	})

	// tokens that should die before any resolving: expired or meant for another
	// service, from issuers spindle has never seen, plus bad signatures on a cached did.
	// lookups count cold fetches because the world has a cache like production
	registerTorture("auth-resolve-abuse", func(r *tortureRun) {
		n := r.load("requests", 400)
		concurrency := int(r.param("concurrency", 16))

		w := newTortureWorld(r)
		w.maxJobs = 2
		user := w.admAddUser("did:plc:authuser", nil)
		forger, err := atcrypto.GeneratePrivateKeyP256()
		if err != nil {
			r.t.Fatal(err)
		}
		w.boot()

		ctx := context.Background()
		nsid := org_tangled.SecretAddSecretNSID
		lxm := syntax.NSID(nsid)
		sign := func(iss syntax.DID, aud string, ttl time.Duration, key atcrypto.PrivateKey) string {
			token, err := auth.SignServiceAuth(iss, aud, ttl, &lxm, key)
			if err != nil {
				panic(err)
			}
			return token
		}
		phase := func(name string, token func(i int) string) (lookups, purges int64) {
			// warm the cache for the real user so only the hostile requests move the counters
			w.admCall(ctx, http.DefaultClient, http.MethodPost, nsid, "", w.admToken(user, nsid), strings.NewReader("{}"), 2)
			tokens := make([]string, n)
			for i := range tokens {
				tokens[i] = token(i)
			}
			l0, p0 := w.ids.lookups.Load(), w.ids.purges.Load()
			work := make(chan int)
			var wg sync.WaitGroup
			for range concurrency {
				wg.Go(func() {
					for i := range work {
						reply := w.admCall(ctx, http.DefaultClient, http.MethodPost, nsid, "", tokens[i], strings.NewReader("{}"), 2)
						r.count(name+"_"+statusKind(reply.status), 1)
					}
				})
			}
			for i := range n {
				work <- i
			}
			close(work)
			wg.Wait()
			return w.ids.lookups.Load() - l0, w.ids.purges.Load() - p0
		}
		fake := func(i int) syntax.DID { return syntax.DID(fmt.Sprintf("did:plc:fake%07d", i)) }

		// the world has a cache like production, so these counts are cold fetches
		expiredLookups, _ := phase("expired_unseen_iss", func(i int) string { return sign(fake(i), w.spindleDid(), -time.Hour, forger) })
		wrongAudLookups, _ := phase("wrong_aud_unseen_iss", func(i int) string { return sign(fake(n+i), "did:web:somewhere.else", time.Minute, forger) })
		badSigLookups, badSigPurges := phase("bad_sig_known_iss", func(int) string { return sign(user.did, w.spindleDid(), time.Minute, forger) })

		r.metric("expired_unseen_iss_cold_lookups", float64(expiredLookups))
		r.metric("wrong_aud_unseen_iss_cold_lookups", float64(wrongAudLookups))
		r.metric("bad_sig_cold_lookups", float64(badSigLookups))
		r.metric("bad_sig_purges", float64(badSigPurges))
		r.check("expired tokens from unseen issuers cost no cold lookup (A2)", expiredLookups <= 5, "%d cold lookups for %d expired tokens, want at most 5", expiredLookups, n)
		r.check("wrong-audience tokens from unseen issuers cost no cold lookup (A2)", wrongAudLookups <= 5, "%d cold lookups for %d tokens meant for another service, want at most 5", wrongAudLookups, n)
		r.check("bad signatures on a cached did don't force a refetch each time (A2)", badSigLookups <= int64(n/10) && badSigPurges <= int64(n/10), "%d purges and %d cold lookups for %d bad signatures, want each at most a tenth", badSigPurges, badSigLookups, n)
	})

	// made-up repo dids whose knot stalls. each refresh holds one of the 256 repo
	// locks across knot io, so a legit refresh that hashes to a held lock waits.
	// the stall is shorter than the knot client's 30s so the run stays short
	registerTorture("unknown-repo-stripes", func(r *tortureRun) {
		attackers := r.load("attackers", 200)
		probes := int(r.param("probes", 40))
		stall := r.duration("stall", 2*time.Second)

		w := newTortureWorld(r)
		w.maxJobs = 2
		slow := w.addKnot()
		fast := w.addKnot()
		evilRepos := w.addRepos(attackers, func(int) (*tortureKnot, syntax.DID) { return slow, "did:plc:evil" }, 0, nil)
		baseRepos := w.addRepos(probes, func(int) (*tortureKnot, syntax.DID) { return fast, "did:plc:legit" }, 0, nil)
		hitRepos := w.addRepos(probes, func(int) (*tortureKnot, syntax.DID) { return fast, "did:plc:legit" }, 0, nil)
		evil := w.admAddUser("did:plc:evil", slow)
		legit := w.admAddUser("did:plc:legit", fast)
		w.boot()

		ctx := context.Background()
		client := &http.Client{Timeout: 3 * time.Minute}
		listSecrets := func(u *admUser, repo *tortureRepo) notifyReply {
			token := w.admToken(u, org_tangled.SecretListSecretsNSID)
			return w.admCall(ctx, client, http.MethodGet, org_tangled.SecretListSecretsNSID, "repo="+repo.did.String(), token, nil, 0)
		}
		probe := func(repos []*tortureRepo, into *latencies) {
			var wg sync.WaitGroup
			for _, repo := range repos {
				wg.Go(func() {
					reply := listSecrets(legit, repo)
					into.add(reply.elapsed)
					if reply.status != http.StatusOK {
						r.count("probe_"+statusKind(reply.status), 1)
					}
				})
			}
			wg.Wait()
		}

		var base, attacked latencies
		probe(baseRepos, &base)

		slow.delay.Store(int64(stall))
		var held sync.WaitGroup
		for _, repo := range evilRepos {
			held.Go(func() {
				reply := listSecrets(evil, repo)
				r.count("attacker_"+statusKind(reply.status), 1)
			})
		}
		time.Sleep(time.Second)
		stripeOf := func(did syntax.DID) uint32 {
			h := fnv.New32a()
			h.Write([]byte(did))
			return h.Sum32() % repoLockStripes
		}
		heldStripes := map[uint32]bool{}
		for _, repo := range evilRepos {
			heldStripes[stripeOf(repo.did)] = true
		}
		var sharing, free []*tortureRepo
		for _, repo := range hitRepos {
			if heldStripes[stripeOf(repo.did)] {
				sharing = append(sharing, repo)
			} else {
				free = append(free, repo)
			}
		}
		var shared, unshared latencies
		var both sync.WaitGroup
		both.Go(func() { probe(sharing, &shared) })
		both.Go(func() { probe(free, &unshared) })
		both.Wait()
		held.Wait()
		for _, l := range []*latencies{&shared, &unshared} {
			l.mu.Lock()
			for _, d := range l.ds {
				attacked.add(d)
			}
			l.mu.Unlock()
		}
		r.metric("legit_sharing_a_held_lock", float64(len(sharing)))
		r.metric("legit_with_a_free_lock", float64(len(free)))
		r.latency("legit_shared_lock", &shared)
		r.latency("legit_free_lock", &unshared)

		r.latency("legit_baseline", &base)
		r.latency("legit_under_attack", &attacked)
		baseP90 := admPercentile(&base, 0.9)
		attackedP90 := admPercentile(&attacked, 0.9)
		if len(free) > 0 {
			r.check("control: a legit refresh on a free lock is unaffected", admPercentile(&unshared, 0.9) <= baseP90+time.Second, "p90 %v on a free lock and %v alone, want within 1s of alone", admPercentile(&unshared, 0.9), baseP90)
		}
		r.check("a legit refresh isn't queued behind stalled ones (A3)", attackedP90 <= baseP90+time.Second, "p90 %v under attack and %v alone with %d attacker dids over 256 locks, want within 1s of alone", attackedP90, baseP90, attackers)
	})
}
