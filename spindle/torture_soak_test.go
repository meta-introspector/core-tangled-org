//go:build torture

package spindle

import (
	"context"
	"fmt"
	"sync"
	"time"

	"github.com/bluesky-social/indigo/atproto/syntax"
	jmodels "github.com/bluesky-social/jetstream/pkg/models"

	"tangled.org/core/api/org_tangled"
)

func init() {
	// steady mixed traffic for a long time, to see what grows that shouldn't
	registerTorture("soak", func(r *tortureRun) {
		knots := r.load("knots", 4)
		perKnot := int(r.param("repos_per_knot", 3))
		length := r.duration("length", 3*time.Minute)
		interval := r.duration("push_interval", time.Second)
		churn := r.duration("collab_interval", 500*time.Millisecond)
		step := "lines 200; sleep " + r.duration("step", 100*time.Millisecond).String()

		commits := int(length/interval)/perKnot + 2
		w := newTortureWorld(r)
		w.maxJobs = int(r.param("workers", 8))
		rs := w.pushWorld(knots, knots*perKnot, commits, map[string]string{"ci.yaml": tortureWorkflow(step)})
		r.note("pushes per knot are serial and spaced like a busy knot, the engine is the fake one")

		ctx, cancel := context.WithTimeout(context.Background(), length)
		defer cancel()
		var st deliveryStats
		var wg sync.WaitGroup
		for _, k := range w.knots {
			var mine []*tortureRepo
			for _, repo := range rs {
				if repo.knot == k {
					mine = append(mine, repo)
				}
			}
			wg.Go(func() {
				next := make(map[*tortureRepo]int)
				tick := time.NewTicker(interval)
				defer tick.Stop()
				for i := 0; ; i++ {
					select {
					case <-ctx.Done():
						return
					case <-tick.C:
					}
					repo := mine[i%len(mine)]
					n := next[repo]
					if n >= len(repo.shas) {
						continue
					}
					old := zeroSha
					if n > 0 {
						old = repo.shas[n-1]
					}
					next[repo] = n + 1
					w.knotOutbox(ctx, []pushDelivery{{repo: repo, ref: "refs/heads/main", oldSha: old, newSha: repo.shas[n]}}, &st)
				}
			})
		}
		wg.Go(func() {
			tick := time.NewTicker(churn)
			defer tick.Stop()
			for i := 0; ; i++ {
				select {
				case <-ctx.Done():
					return
				case <-tick.C:
				}
				repo := rs[i%len(rs)]
				who := syntax.DID(fmt.Sprintf("did:plc:collab%02d", i%26))
				op := jmodels.CommitOperationCreate
				if (i/len(rs))%2 == 1 {
					op = jmodels.CommitOperationDelete
					repo.knot.erase(repo.did, org_tangled.GraphCollaboratorNSID, who.String())
				} else {
					repo.knot.put(repo.did, org_tangled.GraphCollaboratorNSID, who.String(), map[string]string{"createdAt": "2026-01-01T00:00:00Z"})
				}
				w.emitCollaborator(repo, who, op)
			}
		})
		wg.Wait()
		st.report(r, "notify_")
		for gauge, limit := range map[string]float64{"goroutines": 10, "fds": 2, "heap_mb": 5} {
			growth := r.growth(gauge)
			r.check(gauge+" stays flat", growth <= limit, "%s grows %.1f per minute over the second half, want <= %.0f", gauge, growth, limit)
		}

		r.check("queue drains", w.drained(2*time.Minute), "jobs=%v running=%d", w.countRows("select count(*) from jobs"), w.eng.running.Load())
		r.check("nothing left unfinished", w.unfinishedWorkflows() == 0, "%v workflows not finished", w.unfinishedWorkflows())
		r.check("no delivery dropped", st.dropped.Load() == 0, "%d deliveries dropped", st.dropped.Load())
		r.check("retry table drains", r.waitFor(time.Minute, func() bool { return w.countRows("select count(*) from repo_retries") == 0 }), "%v repo retries left", w.countRows("select count(*) from repo_retries"))
		r.metric("pipelines_per_min", w.countRows("select count(*) from pipelines")/length.Minutes())
		r.metric("db_mb_per_1k_pipelines", r.gaugeValue("db_mb")/w.countRows("select count(*) from pipelines")*1000)
	})
}
