//go:build torture

package spindle

import (
	"bufio"
	"bytes"
	"context"
	"fmt"
	"io"
	"io/fs"
	"net"
	"net/http"
	"net/url"
	"os"
	"path/filepath"
	"slices"
	"strconv"
	"strings"
	"sync"
	"sync/atomic"
	"time"

	"github.com/bluesky-social/indigo/atproto/syntax"
	"github.com/gorilla/websocket"

	"tangled.org/core/api/org_tangled"
	"tangled.org/core/api/tangled"
	"tangled.org/core/spindle/db"
	"tangled.org/core/spindle/engine"
	"tangled.org/core/spindle/models"
	pipelinecodec "tangled.org/core/spindle/pipeline"
	"tangled.org/core/spindle/secrets"
)

var (
	tqSeq     atomic.Int64
	tqZeroSha = strings.Repeat("0", 40)
)

// repos with records only, so the queue can tell owners apart without any git
func tqWorld(r *tortureRun, owners, perOwner, workers int) (*tortureWorld, []*tortureRepo) {
	w := newTortureWorld(r)
	w.maxJobs = workers
	k := w.addKnot()
	repos := w.addRepos(owners*perOwner, func(i int) (*tortureKnot, syntax.DID) {
		return k, ownerFor(i, perOwner)
	}, 0, nil)
	w.boot()
	if !w.seed(repos, 3*time.Minute) {
		r.t.Fatalf("only %d of %d repos served after the jetstream seed", w.servedCount(repos), len(repos))
	}
	return w, repos
}

// builds a push pipeline the way runPipeline would hand it to processPipeline, minus the git
func (w *tortureWorld) tqPipeline(repo *tortureRepo, workflows int, steps ...string) (models.PipelineId, tangled.Pipeline, *models.PipelineRecord, error) {
	n := tqSeq.Add(1)
	id := models.PipelineId(fmt.Sprintf("tq%09d", n))
	repoDid := repo.did.String()
	rkey := repo.name
	actor := repo.owner.String()
	tpl := tangled.Pipeline{
		TriggerMetadata: &tangled.Pipeline_TriggerMetadata{
			Kind:  "push",
			Actor: &actor,
			Push:  &tangled.Pipeline_PushTriggerData{NewSha: fmt.Sprintf("%040x", n), OldSha: tqZeroSha, Ref: "refs/heads/main"},
			Repo: &tangled.Pipeline_TriggerRepo{
				Did: repo.owner.String(), Knot: repo.knot.host, Repo: &rkey, RepoDid: &repoDid, DefaultBranch: "main",
			},
		},
	}
	for i := range workflows {
		name := "ci.yaml"
		if workflows > 1 {
			name = fmt.Sprintf("w%d.yaml", i)
		}
		tpl.Workflows = append(tpl.Workflows, &tangled.Pipeline_Workflow{
			Name: name, Engine: "torture", Raw: tortureWorkflow(steps...), Clone: &tangled.Pipeline_CloneOpts{Skip: true},
		})
	}
	record, err := pipelinecodec.FromTangled(id, time.Now(), tpl)
	return id, tpl, record, err
}

// the production enqueue path, row, statuses and the worker wakeup
func (w *tortureWorld) tqEnqueueTimed(lat *latencies, repo *tortureRepo, workflows int, steps ...string) (models.PipelineId, error) {
	id, tpl, record, err := w.tqPipeline(repo, workflows, steps...)
	if err != nil {
		return "", err
	}
	start := time.Now()
	err = w.s.processPipeline(context.Background(), repo.did, tpl, record, nil)
	if lat != nil {
		lat.since(start)
	}
	return id, err
}

func (w *tortureWorld) tqEnqueue(repo *tortureRepo, workflows int, steps ...string) (models.PipelineId, error) {
	return w.tqEnqueueTimed(nil, repo, workflows, steps...)
}

// ids that failed to enqueue stay empty
func (w *tortureWorld) tqEnqueueMany(repos []*tortureRepo, n, par, workflows int, lat *latencies, steps ...string) []models.PipelineId {
	ids := make([]models.PipelineId, n)
	var next atomic.Int64
	var wg sync.WaitGroup
	for range par {
		wg.Go(func() {
			for {
				i := int(next.Add(1)) - 1
				if i >= n {
					return
				}
				id, err := w.tqEnqueueTimed(lat, repos[i%len(repos)], workflows, steps...)
				if err != nil {
					w.r.count("enqueue_error", 1)
					continue
				}
				ids[i] = id
			}
		})
	}
	wg.Wait()
	return ids
}

// pending rows are written with the job, so zero unfinished means everything really ran
func (w *tortureWorld) tqFinished(within time.Duration) bool {
	return w.r.waitFor(within, func() bool { return w.unfinishedWorkflows() == 0 })
}

func (w *tortureWorld) tqWorkflowDone(id models.PipelineId, name string) bool {
	st, err := w.s.db.GetStatus(models.WorkflowId{PipelineId: id, Name: name})
	return err == nil && st.IsFinish()
}

// pending to running, which is the time a job spent waiting for a worker
func (w *tortureWorld) tqStartDelays(ids []models.PipelineId, name string, lat *latencies) {
	for _, id := range ids {
		if id == "" {
			continue
		}
		d, ok, err := w.s.db.WorkflowStartupDelay(context.Background(), models.WorkflowId{PipelineId: id, Name: name})
		if err == nil && ok {
			lat.add(d)
		}
	}
}

func tqQuantile(l *latencies, q float64) time.Duration {
	l.mu.Lock()
	ds := slices.Clone(l.ds)
	l.mu.Unlock()
	if len(ds) == 0 {
		return 0
	}
	slices.Sort(ds)
	return ds[min(len(ds)-1, int(q*float64(len(ds))))]
}

func tqStatus(resp *http.Response) int {
	if resp == nil {
		return 0
	}
	return resp.StatusCode
}

func tqMS(d time.Duration) float64 { return float64(d.Microseconds()) / 1000 }

// highest value each gauge reads while fn runs
func tqPeaks(r *tortureRun, fn func(), gauges ...string) []float64 {
	peaks := make([]float64, len(gauges))
	for i, g := range gauges {
		peaks[i] = r.gaugeValue(g)
	}
	done := make(chan struct{})
	var wg sync.WaitGroup
	wg.Go(func() {
		tick := time.NewTicker(100 * time.Millisecond)
		defer tick.Stop()
		for {
			select {
			case <-done:
				return
			case <-tick.C:
				for i, g := range gauges {
					peaks[i] = max(peaks[i], r.gaugeValue(g))
				}
			}
		}
	})
	fn()
	close(done)
	wg.Wait()
	return peaks
}

// ceiling is relative to the gauge when the phase began, so one phase's leak doesn't fail the next
func tqSettle(r *tortureRun, phase, gauge string, ceiling float64, within time.Duration) {
	ok := r.waitFor(within, func() bool { return r.gaugeValue(gauge) <= ceiling })
	r.check(phase+": "+gauge+" settles", ok, "%s is %.0f after %v, want <= %.0f", gauge, r.gaugeValue(gauge), within, ceiling)
	if ok {
		return
	}
	switch gauge {
	case "goroutines":
		r.dumpGoroutines()
	case "fds":
		tqFdSummary(r)
	}
}

// what the open fds point at, to tell leaked sockets from leaked log files
func tqFdSummary(r *tortureRun) {
	entries, err := os.ReadDir("/proc/self/fd")
	if err != nil {
		return
	}
	kinds := map[string]int{}
	for _, e := range entries {
		target, err := os.Readlink(filepath.Join("/proc/self/fd", e.Name()))
		switch {
		case err != nil:
			kinds["gone"]++
		case strings.HasPrefix(target, "socket:"):
			kinds["socket"]++
		case strings.HasPrefix(target, "pipe:"):
			kinds["pipe"]++
		case strings.HasPrefix(target, "anon_inode:"):
			kinds[target]++
		case strings.HasSuffix(target, ".log"):
			kinds["workflow log"]++
		default:
			kinds["other"]++
		}
	}
	r.note("fds by kind: %v", kinds)
}

func tqDirMB(root string) float64 {
	var total int64
	_ = filepath.WalkDir(root, func(_ string, d fs.DirEntry, err error) error {
		if err != nil || d.IsDir() {
			return nil
		}
		if info, err := d.Info(); err == nil {
			total += info.Size()
		}
		return nil
	})
	return float64(total) / (1 << 20)
}

func tqLargestFileMB(root string) float64 {
	var largest int64
	_ = filepath.WalkDir(root, func(_ string, d fs.DirEntry, err error) error {
		if err != nil || d.IsDir() {
			return nil
		}
		if info, err := d.Info(); err == nil {
			largest = max(largest, info.Size())
		}
		return nil
	})
	return float64(largest) / (1 << 20)
}

func tqFileCount(root string) float64 {
	entries, err := os.ReadDir(root)
	if err != nil {
		return 0
	}
	return float64(len(entries))
}

func tqCountLines(path string) int {
	f, err := os.Open(path)
	if err != nil {
		return -1
	}
	defer f.Close()
	br := bufio.NewReaderSize(f, 1<<20)
	n := 0
	for {
		if _, err := br.ReadString('\n'); err != nil {
			return n
		}
		n++
	}
}

// the shared fake engine plus the output shapes the log scenarios need:
//
//	raw N        N bytes in 64KB writes, no newline
//	dribble N    N bytes in 16 byte writes, no newline
//	longline N   N bytes then one newline
type tqLogEngine struct {
	*tortureEngine
	mu   sync.Mutex
	took map[string]time.Duration
}

// the engine map is read when a job runs, so swapping it before any enqueue is safe
func (w *tortureWorld) tqUseLogEngine() *tqLogEngine {
	e := &tqLogEngine{tortureEngine: w.eng, took: map[string]time.Duration{}}
	w.s.engs["torture"] = e
	return e
}

func (e *tqLogEngine) tookFor(command string) time.Duration {
	e.mu.Lock()
	defer e.mu.Unlock()
	return e.took[command]
}

func tqWriteChunks(out io.Writer, total, chunk int, newline bool) error {
	buf := bytes.Repeat([]byte("x"), chunk)
	for total > 0 {
		k := min(total, chunk)
		if _, err := out.Write(buf[:k]); err != nil {
			return err
		}
		total -= k
	}
	if newline {
		_, err := out.Write([]byte("\n"))
		return err
	}
	return nil
}

func (e *tqLogEngine) RunStep(ctx context.Context, wid models.WorkflowId, w *models.Workflow, idx int, sec []secrets.UnlockedSecret, wfLogger models.WorkflowLogger) error {
	command := strings.TrimSpace(w.Steps[idx].Command())
	verb, arg, _ := strings.Cut(command, " ")
	n, _ := strconv.Atoi(arg)
	start := time.Now()
	var err error
	switch verb {
	case "raw":
		err = tqWriteChunks(wfLogger.DataWriter(idx, "stdout"), n, 64<<10, false)
	case "dribble":
		err = tqWriteChunks(wfLogger.DataWriter(idx, "stdout"), n, 16, false)
	case "longline":
		err = tqWriteChunks(wfLogger.DataWriter(idx, "stdout"), n, 64<<10, true)
	default:
		return e.tortureEngine.RunStep(ctx, wid, w, idx, sec, wfLogger)
	}
	e.mu.Lock()
	e.took[command] = time.Since(start)
	e.mu.Unlock()
	return err
}

func (w *tortureWorld) tqWSURL(nsid, pipeline string, workflows ...string) string {
	q := url.Values{}
	q.Set("pipeline", pipeline)
	for _, name := range workflows {
		q.Add("workflows", name)
	}
	return "ws" + strings.TrimPrefix(w.api.URL, "http") + "/xrpc/" + nsid + "?" + q.Encode()
}

// a tiny receive buffer lets a client that never reads fill the server's send queue fast
func tqDialer(smallRecvBuf bool) *websocket.Dialer {
	d := &websocket.Dialer{HandshakeTimeout: 30 * time.Second}
	if smallRecvBuf {
		d.NetDial = func(network, addr string) (net.Conn, error) {
			c, err := net.Dial(network, addr)
			if err != nil {
				return nil, err
			}
			if tcp, ok := c.(*net.TCPConn); ok {
				_ = tcp.SetReadBuffer(4096)
			}
			return c, nil
		}
	}
	return d
}

func tqDrain(conn *websocket.Conn, bytesRead, msgs *atomic.Int64) {
	for {
		_, p, err := conn.ReadMessage()
		if err != nil {
			return
		}
		bytesRead.Add(int64(len(p)))
		msgs.Add(1)
	}
}

func init() {
	// D1: a big backlog nobody is draining yet, then a restart that has to work it off.
	// the one worker is held by a hung pipeline so the backlog just builds
	registerTorture("queue-backlog", func(r *tortureRun) {
		depth := r.load("jobs", 4000)
		probes := int(r.param("probes", 50))
		par := int(r.param("enqueue_par", 4))
		budget := r.duration("dequeue_budget", 25*time.Millisecond)

		w, repos := tqWorld(r, 10, 3, 1)
		if _, err := w.tqEnqueue(repos[0], 1, "hang"); err != nil {
			r.t.Fatal(err)
		}
		if !r.waitFor(30*time.Second, func() bool { return w.eng.running.Load() == 1 }) {
			r.t.Fatal("the hung pipeline never started")
		}
		baseMB := r.gaugeValue("db_mb")

		var enqueue latencies
		var firstMedian, lastMedian time.Duration
		var writes latencies
		levels := []int{depth / 8, depth / 4, depth / 2, depth}
		for _, level := range levels {
			have := int(w.countRows("select count(*) from jobs"))
			w.tqEnqueueMany(repos, max(level-have, 0), par, 1, &enqueue, "sleep 1ms")

			// the probe takes jobs off the queue itself, a few dozen per level don't matter
			var lat latencies
			stopWrites := make(chan struct{})
			var wg sync.WaitGroup
			wg.Go(func() {
				wid := models.WorkflowId{PipelineId: "tq-probe", Name: "ci.yaml"}
				for {
					select {
					case <-stopWrites:
						return
					case <-time.After(2 * time.Millisecond):
					}
					start := time.Now()
					if err := w.s.db.StatusPending(wid, nil); err != nil {
						r.count("status_write", 1)
					}
					writes.since(start)
				}
			})
			for range probes {
				start := time.Now()
				if _, err := w.s.db.DequeueJob(context.Background(), nil); err != nil {
					r.count("dequeue_probe", 1)
				}
				lat.since(start)
			}
			close(stopWrites)
			wg.Wait()

			r.latency(fmt.Sprintf("dequeue_at_%d", level), &lat)
			if level == levels[0] {
				firstMedian = tqQuantile(&lat, 0.5)
			}
			lastMedian = tqQuantile(&lat, 0.5)
		}
		r.latency("enqueue", &enqueue)
		r.latency("status_write_during_dequeue", &writes)
		have := int(w.countRows("select count(*) from jobs"))
		r.metric("queued_at_peak", float64(have))
		r.metric("db_kb_per_queued_job", (r.gaugeValue("db_mb")-baseMB)*1024/float64(max(have, 1)))

		r.metric("dequeue_ms_per_1k_queued", tqMS(lastMedian)/float64(max(have, 1))*1000)
		r.check("D1 dequeue cost is flat in queue depth", lastMedian <= 3*firstMedian+500*time.Microsecond,
			"median dequeue %v at depth %d vs %v at depth %d", lastMedian, levels[len(levels)-1], firstMedian, levels[0])
		r.check("D1 dequeue at full depth fits its budget", lastMedian <= budget, "median dequeue %v at depth %d, budget %v", lastMedian, have, budget)
		r.check("D1 a dequeue doesn't stall other writers", tqQuantile(&writes, 0.99) <= 250*time.Millisecond,
			"status write p99 %v while dequeues ran", tqQuantile(&writes, 0.99))
		r.check("enqueue stays fast under the backlog", tqQuantile(&enqueue, 0.99) <= 250*time.Millisecond, "enqueue p99 %v", tqQuantile(&enqueue, 0.99))

		// a restart with the whole backlog waiting, more workers this time
		w.stop()
		w.maxJobs = int(r.param("drain_workers", 8))
		bootStart := time.Now()
		w.boot()
		r.metric("boot_s", time.Since(bootStart).Seconds())

		total := int(w.countRows("select count(*) from jobs"))
		marks := []float64{0.75, 0.5, 0.25, 0}
		at := make([]time.Duration, len(marks))
		drainStart := time.Now()
		drained := true
		for i, m := range marks {
			target := int(float64(total) * m)
			if !r.waitFor(4*time.Minute, func() bool { return int(w.countRows("select count(*) from jobs")) <= target }) {
				drained = false
				break
			}
			at[i] = time.Since(drainStart)
		}
		r.check("queue drains after the restart", drained, "%v jobs still queued", w.countRows("select count(*) from jobs"))
		if drained && at[0] > 0 && at[3] > at[2] {
			first := float64(total) / 4 / at[0].Seconds()
			last := float64(total) / 4 / (at[3] - at[2]).Seconds()
			r.metric("drain_first_quarter_per_s", first)
			r.metric("drain_last_quarter_per_s", last)
			r.check("D1 drain rate doesn't depend on how deep the queue is", first >= 0.7*last,
				"%.0f jobs/s over the first quarter vs %.0f jobs/s over the last", first, last)
		}
		r.note("the repo schedule refresh warnings in this run are the records-only repos having no git, harness noise")
		r.note("the fake engine does no work, drain rates are about dequeue and bookkeeping only. probe-dequeued jobs and the hung pipeline are left unfinished on purpose")
	})

	// Q3: one owner floods the queue, a few small owners push a little
	registerTorture("queue-fairness", func(r *tortureRun) {
		flood := r.load("flood", 1500)
		smallOwners := int(r.param("small_owners", 5))
		smallJobs := int(r.param("small_jobs", 3))
		workers := int(r.param("workers", 4))
		floodStep := r.duration("flood_step", 100*time.Millisecond)
		hogStep := r.duration("hog_step", 2*time.Second)

		w, repos := tqWorld(r, 1+smallOwners, 1, workers)
		floodRepo, smallRepos := repos[0], repos[1:]
		floodOwner := floodRepo.owner.String()

		floodIDs := w.tqEnqueueMany(repos[:1], flood, 4, 1, nil, "sleep "+floodStep.String())
		if !r.waitFor(time.Minute, func() bool { return w.eng.started.Load() >= int64(workers*3) }) {
			r.t.Fatal("the flood never started running")
		}
		ahead := len(w.eng.startOrder())
		r.metric("queued_when_smalls_arrive", w.countRows("select count(*) from jobs"))

		var smallIDs []models.PipelineId
		for range smallJobs {
			smallIDs = append(smallIDs, w.tqEnqueueMany(smallRepos, smallOwners, 1, 1, nil, "sleep "+floodStep.String())...)
		}
		done := r.waitFor(5*time.Minute, func() bool {
			for _, id := range smallIDs {
				if !w.tqWorkflowDone(id, "ci.yaml") {
					return false
				}
			}
			return true
		})
		var delay latencies
		w.tqStartDelays(smallIDs, "ci.yaml", &delay)
		r.latency("small_owner_start_delay", &delay)

		order := w.eng.startOrder()
		firstSmall := -1
		for i := ahead; i < len(order); i++ {
			if order[i] != floodOwner {
				firstSmall = i
				break
			}
		}
		r.metric("flood_starts_ahead_of_first_small", float64(firstSmall-ahead))
		r.metric("flood_starts_total", float64(flood))
		r.check("small owners finish while the flood is still queued", done && w.countRows("select count(*) from jobs") > 0,
			"done=%v queued=%v", done, w.countRows("select count(*) from jobs"))
		r.check("Q3 a small owner is only ever behind about one round of flood jobs", firstSmall >= 0 && firstSmall-ahead <= 2*workers,
			"%d flood jobs started after the small ones were queued and before the first small one", firstSmall-ahead)
		r.check("Q3 small owners start within a few job lengths", tqQuantile(&delay, 0.99) <= 5*floodStep+500*time.Millisecond,
			"p99 wait %v with %v jobs and %d workers", tqQuantile(&delay, 0.99), floodStep, workers)
		r.check("the flood drains", w.tqFinished(10*time.Minute), "%v workflows unfinished", w.unfinishedWorkflows())
		_ = floodIDs

		// no preemption, so a flooder with long jobs can hold every worker for a whole job
		hogIDs := w.tqEnqueueMany(repos[:1], workers, workers, 1, nil, "sleep "+hogStep.String())
		if r.waitFor(30*time.Second, func() bool { return w.eng.running.Load() >= int64(workers) }) {
			small, err := w.tqEnqueue(smallRepos[0], 1, "sleep 10ms")
			if err != nil {
				r.t.Fatal(err)
			}
			r.waitFor(time.Minute, func() bool { return w.tqWorkflowDone(small, "ci.yaml") })
			var hog latencies
			w.tqStartDelays([]models.PipelineId{small}, "ci.yaml", &hog)
			r.metric("small_wait_behind_hog_ms", tqMS(tqQuantile(&hog, 0.5)))
			r.note("a small owner waits for a whole flooder job when every worker holds one (%v here), a flooder can pick any length up to the workflow timeout. that is policy, not a bug, so no check", hogStep)
		} else {
			r.check("hog jobs occupy every worker", false, "only %d running", w.eng.running.Load())
		}
		_ = hogIDs
	})

	// Q1 and W2: restarts with work in flight, and a worker that wakes into a database error
	registerTorture("queue-restart-mid-run", func(r *tortureRun) {
		hung := r.load("hung", 6)
		queued := r.load("queued", 30)
		recoverWait := r.duration("recover_wait", 20*time.Second)
		rounds := r.load("wake_rounds", 80)
		lockHold := r.duration("lock_hold", 7*time.Second)
		wakeStep := r.duration("wake_step", 150*time.Millisecond)

		w, repos := tqWorld(r, 3, 1, hung+2)
		startHung := func(tag string) []models.PipelineId {
			ids := w.tqEnqueueMany(repos, hung, 2, 1, nil, "hang")
			if !r.waitFor(30*time.Second, func() bool { return w.eng.running.Load() >= int64(hung) }) {
				r.t.Fatalf("%s: only %d of %d hung workflows started", tag, w.eng.running.Load(), hung)
			}
			return ids
		}

		// clean restart: queued jobs have to survive it and the running ones must end up terminal
		startHung("clean")
		w.tqEnqueueMany(repos, queued, 2, 1, nil, "sleep 50ms")
		w.stop()
		r.check("a clean stop destroys every running workflow", w.eng.running.Load() == 0, "%d still running", w.eng.running.Load())
		bootStart := time.Now()
		w.boot()
		finished := w.tqFinished(2 * time.Minute)
		r.metric("clean_restart_s", time.Since(bootStart).Seconds())
		r.check("queued jobs survive a clean restart and finish", finished, "%v workflows pending or running", w.unfinishedWorkflows())

		// crash: a killed process never wrote the terminal row for what it was running. we model it
		// by erasing those rows after a clean stop, the job rows are already gone at dequeue
		crashed := startHung("crash")
		w.stop()
		w.tqEraseTerminals(crashed)
		w.boot()
		recovered := r.waitFor(recoverWait, func() bool { return w.unfinishedWorkflows() == 0 })
		r.metric("unfinished_after_crash", w.unfinishedWorkflows())
		r.check("Q1 nothing stays pending or running forever after a crash restart", recovered,
			"%v workflows pending or running %v after the restart, want 0", w.unfinishedWorkflows(), recoverWait)

		// W2 part one: two enqueues at once while every worker is idle
		if !w.tqFinished(time.Minute) {
			r.note("workflows from the crash step are still unfinished, wake rounds run on top of them")
		}
		var ids []models.PipelineId
		var idsMu sync.Mutex
		for range rounds {
			var wg sync.WaitGroup
			for i := range 2 {
				wg.Go(func() {
					id, err := w.tqEnqueue(repos[i%len(repos)], 1, "sleep "+wakeStep.String())
					if err != nil {
						r.count("enqueue_error", 1)
						return
					}
					idsMu.Lock()
					ids = append(ids, id)
					idsMu.Unlock()
				})
			}
			wg.Wait()
			r.waitFor(30*time.Second, func() bool {
				return w.countRows("select count(*) from jobs") == 0 && w.eng.running.Load() == 0
			})
		}
		// pairs arriving while workers finish earlier jobs, so some are between a job and parking
		pairs := r.load("wake_pairs", 200)
		pace := r.duration("wake_pace", 100*time.Millisecond)
		var storm sync.WaitGroup
		for range pairs {
			for i := range 2 {
				storm.Go(func() {
					id, err := w.tqEnqueue(repos[i%len(repos)], 1, "sleep "+wakeStep.String())
					if err != nil {
						r.count("enqueue_error", 1)
						return
					}
					idsMu.Lock()
					ids = append(ids, id)
					idsMu.Unlock()
				})
			}
			time.Sleep(pace)
		}
		storm.Wait()
		r.waitFor(30*time.Second, func() bool { return w.eng.running.Load() == 0 && w.countRows("select count(*) from jobs") == 0 })
		var delay latencies
		w.tqStartDelays(ids, "ci.yaml", &delay)
		r.latency("idle_worker_pickup", &delay)
		lost := 0
		delay.mu.Lock()
		for _, d := range delay.ds {
			if d >= wakeStep {
				lost++
			}
		}
		delay.mu.Unlock()
		r.metric("pickups_slower_than_one_job", float64(lost))
		r.check("W2 a second enqueue wakes a second idle worker", lost == 0,
			"%d of %d jobs waited a whole job length with idle workers around", lost, len(ids))
		r.note("the wake race is narrow, a clean result here doesn't prove the channel is safe")

		// W2 part two: a worker wakes into a locked database, errors and parks, nothing wakes it again
		startedBefore := w.eng.started.Load()
		id, tpl, record, err := w.tqPipeline(repos[0], 1, "sleep 10ms")
		if err != nil {
			r.t.Fatal(err)
		}
		if err := w.s.db.EnqueuePipeline(context.Background(), repos[0].did.String(), record, nil, tpl, "", "", nil); err != nil {
			r.t.Fatal(err)
		}
		conn, err := w.s.db.Conn(context.Background())
		if err != nil {
			r.t.Fatal(err)
		}
		if _, err := conn.ExecContext(context.Background(), "begin immediate"); err != nil {
			r.t.Fatal(err)
		}
		select {
		case w.s.jobWake <- struct{}{}:
		default:
		}
		time.Sleep(lockHold)
		_, _ = conn.ExecContext(context.Background(), "rollback")
		conn.Close()
		resumed := r.waitFor(15*time.Second, func() bool { return w.eng.started.Load() > startedBefore })
		r.check("W2 the queue resumes after a dequeue error with no new enqueue", resumed,
			"job %s started=%v within %v of the lock being released, want started", id, resumed, 15*time.Second)
		select {
		case w.s.jobWake <- struct{}{}:
		default:
		}
	})

	// L1, Q2: output that never ends a line, a lot of output, and many workflows at once
	registerTorture("logs-flood", func(r *tortureRun) {
		rawMB := int(r.param("raw_mb", 64))
		dribbleKB := int(r.param("dribble_kb", 2048))
		logMB := int(r.param("log_mb", 24))
		logWorkflows := int(r.param("log_workflows", 4))
		many := r.load("many_workflows", 150)
		slots := int(r.param("slots", 4))
		capMB := r.param("log_cap_mb", 16)
		heapBudget := r.param("heap_budget_mb", 48)
		dribbleBudget := r.duration("dribble_budget", 500*time.Millisecond)

		w, repos := tqWorld(r, 1, 1, 4)
		eng := w.tqUseLogEngine()
		repo := repos[0]
		logDir := filepath.Join(w.dir, "logs")
		r.gauge("log_dir_mb", func() float64 { return tqDirMB(logDir) })
		baseGoroutines := r.gaugeValue("goroutines")
		baseFds := r.gaugeValue("fds")

		// newline-less output sits in the writer's pending buffer until a newline shows up
		rawCmd := fmt.Sprintf("raw %d", rawMB<<20)
		baseHeap := r.gaugeValue("heap_mb")
		peaks := tqPeaks(r, func() {
			if _, err := w.tqEnqueue(repo, 1, rawCmd); err != nil {
				r.t.Fatal(err)
			}
			if !w.tqFinished(5 * time.Minute) {
				r.check("raw output workflow finishes", false, "still unfinished after 5m")
			}
		}, "heap_mb", "rss_mb")
		r.metric("raw_heap_growth_mb", peaks[0]-baseHeap)
		r.metric("raw_rss_peak_mb", peaks[1])
		r.metric("raw_step_s", eng.tookFor(rawCmd).Seconds())
		r.check("L1 output without newlines doesn't pile up in memory", peaks[0]-baseHeap <= heapBudget,
			"heap grew %.0fMB while a step wrote %dMB with no newline, budget %.0fMB", peaks[0]-baseHeap, rawMB, heapBudget)

		// small writes against a long pending line rescan it every time
		dribbleCmd := fmt.Sprintf("dribble %d", dribbleKB<<10)
		if _, err := w.tqEnqueue(repo, 1, dribbleCmd); err != nil {
			r.t.Fatal(err)
		}
		w.tqFinished(5 * time.Minute)
		r.metric("dribble_step_s", eng.tookFor(dribbleCmd).Seconds())
		r.check("L1 a long line written in small chunks costs linear time", eng.tookFor(dribbleCmd) <= dribbleBudget,
			"%dKB in 16 byte writes took %v, budget %v", dribbleKB, eng.tookFor(dribbleCmd), dribbleBudget)

		// plain lines, a lot of them
		logCmd := fmt.Sprintf("log %d", logMB<<20)
		if _, err := w.tqEnqueue(repo, logWorkflows, logCmd); err != nil {
			r.t.Fatal(err)
		}
		w.tqFinished(5 * time.Minute)
		largest := tqLargestFileMB(logDir)
		r.metric("largest_log_file_mb", largest)
		r.metric("log_dir_mb_after_flood", tqDirMB(logDir))
		r.check("L1 a workflow's log file is capped", largest <= capMB,
			"largest log file is %.0fMB, want <= %.0fMB", largest, capMB)
		r.note("the log file cap is a placeholder, spindle has none today so the number is a policy choice")

		// many workflows with few slots, how many log files and goroutines wait around
		w.eng.slots = engine.NewSemaphoreSlotter(slots)
		var fdPeak, goroutinePeak float64
		peaks = tqPeaks(r, func() {
			if _, err := w.tqEnqueue(repo, many, "lines 100; sleep 200ms"); err != nil {
				r.t.Fatal(err)
			}
			w.tqFinished(5 * time.Minute)
		}, "fds", "goroutines")
		fdPeak, goroutinePeak = peaks[0], peaks[1]
		r.metric("many_fd_peak_over_base", fdPeak-baseFds)
		r.metric("many_goroutine_peak_over_base", goroutinePeak-baseGoroutines)
		r.check("Q2 log files are only open for workflows that hold a slot", fdPeak-baseFds <= float64(slots)+32,
			"%d workflows on %d slots peaked %.0f fds over the baseline", many, slots, fdPeak-baseFds)
		r.note("many_workflows has no cap in spindle (Q2), this only measures what a pipeline that wide costs. the log engine writes real files, the numbers are about spindle's writer and bookkeeping, nothing an engine does")

		tqSettle(r, "after the floods", "goroutines", baseGoroutines+30, 30*time.Second)
		tqSettle(r, "after the floods", "fds", baseFds+64, 30*time.Second)
	})

	// W1, LV1: many subscribers, readers that stop reading, vanishing clients and crafted requests
	registerTorture("logs-subscribers", func(r *tortureRun) {
		subs := r.load("subscribers", 300)
		slow := r.load("slow_readers", 60)
		churn := r.load("churn", 400)
		repeat := r.load("repeat_workflows", 1000)
		slowWait := r.duration("slow_wait", 70*time.Second)
		backlogMB := int(r.param("backlog_mb", 32))
		oversizeMB := int(r.param("oversize_mb", 64))

		w, repos := tqWorld(r, 1, 1, 4)
		w.tqUseLogEngine()
		repo := repos[0]
		logDir := filepath.Join(w.dir, "logs")
		logSize := func(id models.PipelineId) int64 {
			fi, err := os.Stat(models.LogFilePath(logDir, models.WorkflowId{PipelineId: id, Name: "ci.yaml"}))
			if err != nil {
				return 0
			}
			return fi.Size()
		}

		small, err := w.tqEnqueue(repo, 1, "lines 200", "hang")
		if err != nil {
			r.t.Fatal(err)
		}
		big, err := w.tqEnqueue(repo, 1, fmt.Sprintf("log %d", backlogMB<<20), "hang")
		if err != nil {
			r.t.Fatal(err)
		}
		if !r.waitFor(time.Minute, func() bool { return w.eng.running.Load() >= 2 && logSize(big) >= int64(backlogMB)<<20 }) {
			r.t.Fatal("the running pipelines never got their logs written")
		}
		smallURL := w.tqWSURL(org_tangled.CiSubscribePipelineLogsNSID, string(small), "ci.yaml")
		bigURL := w.tqWSURL(org_tangled.CiSubscribePipelineLogsNSID, string(big), "ci.yaml")
		baseGoroutines := r.gaugeValue("goroutines")
		baseFds := r.gaugeValue("fds")

		// a reconnect herd, every viewer reads the running log from the start
		var first latencies
		var bytesRead, msgs atomic.Int64
		conns := make([]*websocket.Conn, subs)
		sem := make(chan struct{}, 50)
		var wg sync.WaitGroup
		herdStart := time.Now()
		for i := range subs {
			wg.Go(func() {
				sem <- struct{}{}
				start := time.Now()
				conn, _, err := tqDialer(false).Dial(smallURL, nil)
				<-sem
				if err != nil {
					r.count("dial", 1)
					return
				}
				_ = conn.SetReadDeadline(time.Now().Add(30 * time.Second))
				_, p, err := conn.ReadMessage()
				if err != nil {
					r.count("first_message", 1)
					conn.Close()
					return
				}
				first.since(start)
				bytesRead.Add(int64(len(p)))
				_ = conn.SetReadDeadline(time.Time{})
				conns[i] = conn
				go tqDrain(conn, &bytesRead, &msgs)
			})
		}
		wg.Wait()
		r.latency("herd_first_message", &first)
		r.metric("herd_connect_s", time.Since(herdStart).Seconds())
		r.metric("goroutines_per_subscriber", (r.gaugeValue("goroutines")-baseGoroutines)/float64(subs))
		r.metric("fds_per_subscriber", (r.gaugeValue("fds")-baseFds)/float64(subs))
		time.Sleep(3 * time.Second)
		r.metric("herd_bytes_read", float64(bytesRead.Load()))
		for _, c := range conns {
			if c != nil {
				c.Close()
			}
		}
		tqSettle(r, "herd leaves", "goroutines", baseGoroutines+30, 30*time.Second)
		tqSettle(r, "herd leaves", "fds", baseFds+30, 30*time.Second)

		// readers that stay connected and never read, with more backlog than the socket buffers hold
		baseGoroutines, baseFds = r.gaugeValue("goroutines"), r.gaugeValue("fds")
		var slowConns []*websocket.Conn
		for range slow {
			conn, _, err := tqDialer(true).Dial(bigURL, nil)
			if err != nil {
				r.count("slow_dial", 1)
				continue
			}
			slowConns = append(slowConns, conn)
		}
		time.Sleep(5 * time.Second)
		r.metric("slow_goroutines_per_reader_at_5s", (r.gaugeValue("goroutines")-baseGoroutines)/float64(max(len(slowConns), 1)))
		time.Sleep(max(slowWait-5*time.Second, 0))
		afterWait := r.gaugeValue("goroutines")
		r.metric("slow_goroutines_per_reader_at_end", (afterWait-baseGoroutines)/float64(max(len(slowConns), 1)))
		r.metric("slow_fds_over_base", r.gaugeValue("fds")-baseFds)
		r.check("W1 handlers of readers that stopped reading are released", afterWait <= baseGoroutines+30,
			"%.0f goroutines %v after %d clients stopped reading, want <= %.0f (baseline %.0f + 30)", afterWait, slowWait, len(slowConns), baseGoroutines+30, baseGoroutines)
		for _, c := range slowConns {
			c.UnderlyingConn().Close()
		}
		tqSettle(r, "slow readers leave", "goroutines", baseGoroutines+30, 15*time.Second)
		tqSettle(r, "slow readers leave", "fds", baseFds+30, 15*time.Second)

		// clients that read one message and leave. the server is still holding unsent backlog for them
		for _, abrupt := range []bool{false, true} {
			baseGoroutines, baseFds = r.gaugeValue("goroutines"), r.gaugeValue("fds")
			sem = make(chan struct{}, 25)
			for range churn {
				wg.Go(func() {
					sem <- struct{}{}
					defer func() { <-sem }()
					conn, _, err := tqDialer(false).Dial(smallURL, nil)
					if err != nil {
						r.count("churn_dial", 1)
						return
					}
					_ = conn.SetReadDeadline(time.Now().Add(10 * time.Second))
					_, _, _ = conn.ReadMessage()
					if abrupt {
						conn.UnderlyingConn().Close()
					} else {
						conn.Close()
					}
				})
			}
			wg.Wait()
			phase := "churn with a close frame"
			if abrupt {
				phase = "churn without a close frame"
			}
			tqSettle(r, phase, "goroutines", baseGoroutines+30, 15*time.Second)
			tqSettle(r, phase, "fds", baseFds+30, 15*time.Second)
		}

		// one request that repeats a valid workflow name
		baseGoroutines, baseFds = r.gaugeValue("goroutines"), r.gaugeValue("fds")
		names := slices.Repeat([]string{"ci.yaml"}, repeat)
		dupURL := w.tqWSURL(org_tangled.CiSubscribePipelineLogsNSID, string(small), names...)
		if conn, _, err := tqDialer(false).Dial(dupURL, nil); err != nil {
			r.count("repeat_dial", 1)
		} else {
			time.Sleep(2 * time.Second)
			delta := r.gaugeValue("goroutines") - baseGoroutines
			r.metric("repeat_request_goroutines", delta)
			r.check("W1 a repeated workflows= param costs the same as one", delta <= 50,
				"one connection with %d copies of the same workflow holds %.0f goroutines", repeat, delta)
			conn.Close()
		}
		tqSettle(r, "repeated workflows", "goroutines", baseGoroutines+30, 15*time.Second)

		// the legacy route, with workflow names the pipeline doesn't have
		baseGoroutines, baseFds = r.gaugeValue("goroutines"), r.gaugeValue("fds")
		ghosts := make([]string, repeat)
		for i := range ghosts {
			ghosts[i] = fmt.Sprintf("ghost%d", i)
		}
		legacyURL := w.tqWSURL(tangled.CiSubscribePipelineLogsNSID, string(small), ghosts...)
		conn, resp, err := tqDialer(false).Dial(legacyURL, nil)
		rejected := err != nil && resp != nil && resp.StatusCode >= 400 && resp.StatusCode < 500
		if err == nil {
			time.Sleep(2 * time.Second)
			r.metric("legacy_ghost_goroutines", r.gaugeValue("goroutines")-baseGoroutines)
			conn.Close()
		}
		r.check("W1 the legacy route rejects workflow names the pipeline lacks", rejected,
			"upgrade with %d unknown workflows: rejected=%v (status %d), want a 4xx", repeat, rejected, tqStatus(resp))
		tqSettle(r, "legacy ghosts", "goroutines", baseGoroutines+30, 15*time.Second)

		// one huge message from a client, the server reads it all into memory
		baseGoroutines, baseFds = r.gaugeValue("goroutines"), r.gaugeValue("fds")
		payload := bytes.Repeat([]byte{1}, oversizeMB<<20)
		if conn, _, err := tqDialer(false).Dial(smallURL, nil); err != nil {
			r.count("oversize_dial", 1)
		} else {
			before := r.gaugeValue("rss_mb")
			peaks := tqPeaks(r, func() {
				if err := conn.WriteMessage(websocket.BinaryMessage, payload); err != nil {
					r.count("oversize_write", 1)
				}
				time.Sleep(3 * time.Second)
			}, "rss_mb")
			r.metric("oversize_server_rss_growth_mb", peaks[0]-before)
			r.check("W1 a client message has a size limit", peaks[0]-before <= 16,
				"rss grew %.0fMB while a client sent one %dMB message, want <= 16MB", peaks[0]-before, oversizeMB)
			conn.Close()
		}
		payload = nil
		tqSettle(r, "oversize", "goroutines", baseGoroutines+30, 15*time.Second)

		// LV1: a finished workflow with a line over 64KB, replayed from the archive
		baseGoroutines, baseFds = r.gaugeValue("goroutines"), r.gaugeValue("fds")
		long, err := w.tqEnqueue(repo, 1, "longline 300000", "lines 50")
		if err != nil {
			r.t.Fatal(err)
		}
		wid := models.WorkflowId{PipelineId: long, Name: "ci.yaml"}
		if !r.waitFor(time.Minute, func() bool { return w.tqWorkflowDone(long, "ci.yaml") }) {
			r.t.Fatal("the long line workflow never finished")
		}
		archived := r.waitFor(30*time.Second, func() bool {
			_, err := w.s.db.GetFinishedLog(wid)
			return err == nil
		})
		if !archived {
			r.note("the log was never archived in this setup, the replay below reads the local file and can't show LV1")
		}
		want := tqCountLines(models.LogFilePath(logDir, wid))
		got := 0
		if conn, _, err := tqDialer(false).Dial(w.tqWSURL(org_tangled.CiSubscribePipelineLogsNSID, string(long), "ci.yaml"), nil); err != nil {
			r.count("replay_dial", 1)
		} else {
			_ = conn.SetReadDeadline(time.Now().Add(30 * time.Second))
			for {
				if _, _, err := conn.ReadMessage(); err != nil {
					break
				}
				got++
			}
			conn.Close()
		}
		r.metric("replay_events_wanted", float64(want))
		r.metric("replay_events_got", float64(got))
		if archived {
			r.check("LV1 an archived log replays every line even past 64KB", got == want,
				"%d events delivered, the log has %d lines", got, want)
		}
		tqSettle(r, "end", "goroutines", baseGoroutines+30, 15*time.Second)
	})

	// G1: pipelines and statuses at a steady rate for a few minutes, what grows and what slows
	registerTorture("db-growth", func(r *tortureRun) {
		soak := r.duration("soak", 3*time.Minute)
		perSec := r.param("per_s", 30)
		workflows := int(r.param("workflows", 3))
		owners := r.load("owners", 10)

		w, repos := tqWorld(r, owners, 2, 8)
		logDir := filepath.Join(w.dir, "logs")
		r.gauge("log_files", func() float64 { return tqFileCount(logDir) })
		baseMB := r.gaugeValue("db_mb")

		var recentEarly, recentLate, rareEarly, rareLate latencies
		probe := func(repo *tortureRepo, elapsed time.Duration) {
			early := elapsed < soak/3
			late := elapsed > 2*soak/3
			start := time.Now()
			if _, _, _, err := w.s.db.QueryPipelines(context.Background(), repo.did.String(), nil, "", nil, 50); err != nil {
				r.count("query", 1)
			}
			switch {
			case early:
				recentEarly.since(start)
			case late:
				recentLate.since(start)
			}
			start = time.Now()
			if _, _, _, err := w.s.db.QueryPipelines(context.Background(), repo.did.String(), nil, "", []string{"manual"}, 30); err != nil {
				r.count("query", 1)
			}
			switch {
			case early:
				rareEarly.since(start)
			case late:
				rareLate.since(start)
			}
		}

		var enqueue latencies
		interval := time.Duration(float64(time.Second) / perSec)
		begin := time.Now()
		next := begin
		lastProbe := begin
		sent := 0
		for time.Since(begin) < soak {
			// half the pipelines go to one repo so its history is long enough for the query probes
			repo := repos[0]
			if sent%2 == 1 {
				repo = repos[sent%len(repos)]
			}
			if _, err := w.tqEnqueueTimed(&enqueue, repo, workflows, "lines 20"); err != nil {
				r.count("enqueue_error", 1)
			}
			sent++
			if time.Since(lastProbe) >= 5*time.Second {
				probe(repos[0], time.Since(begin))
				lastProbe = time.Now()
			}
			next = next.Add(interval)
			time.Sleep(time.Until(next))
		}
		took := time.Since(begin)
		r.rate("pipelines_enqueued", sent, took)
		r.latency("enqueue", &enqueue)
		r.metric("queued_at_end_of_load", w.countRows("select count(*) from jobs"))
		r.check("the queue keeps up with the load", w.countRows("select count(*) from jobs") <= 50,
			"%v jobs still queued at the end of the load", w.countRows("select count(*) from jobs"))
		w.tqFinished(2 * time.Minute)

		pipelines := w.countRows("select count(*) from pipelines")
		statuses := w.countRows("select count(*) from workflow_statuses")
		growthMB := r.gaugeValue("db_mb") - baseMB
		r.metric("pipelines", pipelines)
		r.metric("status_rows", statuses)
		r.metric("db_growth_mb", growthMB)
		r.metric("db_kb_per_pipeline", growthMB*1024/max(pipelines, 1))
		r.metric("db_gb_per_month_at_this_rate", growthMB*1024/max(pipelines, 1)*perSec*86400*30/1e6)
		r.metric("log_dir_files", tqFileCount(logDir))
		r.latency("query_recent_early", &recentEarly)
		r.latency("query_recent_late", &recentLate)
		r.latency("query_rare_kind_early", &rareEarly)
		r.latency("query_rare_kind_late", &rareLate)

		r.check("QP1 listing a repo's recent pipelines doesn't slow down as history grows",
			recentLate.len() == 0 || tqQuantile(&recentLate, 0.5) <= 2*tqQuantile(&recentEarly, 0.5)+300*time.Microsecond,
			"median %v late vs %v early", tqQuantile(&recentLate, 0.5), tqQuantile(&recentEarly, 0.5))
		r.check("QP1 a rare kind filter doesn't walk the whole history",
			rareLate.len() == 0 || tqQuantile(&rareLate, 0.5) <= 2*tqQuantile(&rareEarly, 0.5)+300*time.Microsecond,
			"median %v late vs %v early with no matching rows", tqQuantile(&rareLate, 0.5), tqQuantile(&rareEarly, 0.5))
		archived := w.countRows("select count(*) from mill_artifacts")
		r.metric("archived_logs", archived)
		if archived > 0 {
			r.check("G1 a log that is archived leaves local disk", tqFileCount(logDir) <= 10,
				"%.0f log files in the log dir with %.0f archived, want <= 10", tqFileCount(logDir), archived)
		} else {
			r.note("no log was archived in this setup, so log disk growth shows in log_dir_files but isn't checked")
		}
		r.note("one workflow is %d statuses at least (pending, running, success). the fake engine writes %s of log per workflow, the db numbers are bookkeeping only", 3, "20 lines")
	})
}

// a killed process never writes its last status, so the terminal rows go away
func (w *tortureWorld) tqEraseTerminals(ids []models.PipelineId) {
	d, err := db.Make(context.Background(), w.dbPath())
	if err != nil {
		w.r.t.Fatal(err)
	}
	defer d.Close()
	for _, id := range ids {
		if id == "" {
			continue
		}
		if _, err := d.Exec(`delete from workflow_statuses where pipeline_id = ? and status not in ('pending', 'running')`, string(id)); err != nil {
			w.r.t.Fatal(err)
		}
	}
}
