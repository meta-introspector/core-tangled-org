//go:build torture

package spindle

import (
	"bytes"
	"context"
	"encoding/json"
	"fmt"
	"io"
	"math"
	"net/http"
	"net/http/cgi"
	"net/http/httptest"
	"net/url"
	"os"
	"os/exec"
	"path/filepath"
	"sort"
	"strconv"
	"strings"
	"sync"
	"sync/atomic"
	"time"

	"github.com/bluesky-social/indigo/atproto/atcrypto"
	"github.com/bluesky-social/indigo/atproto/auth"
	"github.com/bluesky-social/indigo/atproto/identity"
	"github.com/bluesky-social/indigo/atproto/syntax"
	jmodels "github.com/bluesky-social/jetstream/pkg/models"
	"github.com/sethvargo/go-envconfig"

	"tangled.org/core/api/org_tangled"
	"tangled.org/core/idresolver"
	"tangled.org/core/repoverify"
	"tangled.org/core/spindle/config"
	"tangled.org/core/spindle/db"
	"tangled.org/core/spindle/knotclient"
	"tangled.org/core/spindle/models"
	"tangled.org/core/spindle/quota"
	"tangled.org/core/tapc"
	"tangled.org/core/xrpc/serviceauth"
)

// one directory for every did, so knots can be did:web on loopback and still sign
type tortureDirectory struct {
	mu      sync.RWMutex
	ids     map[syntax.DID]*identity.Identity
	delay   atomic.Int64
	lookups atomic.Int64
	purges  atomic.Int64
}

func (d *tortureDirectory) put(id identity.Identity) {
	d.mu.Lock()
	defer d.mu.Unlock()
	d.ids[id.DID] = &id
}

func (d *tortureDirectory) LookupDID(ctx context.Context, did syntax.DID) (*identity.Identity, error) {
	d.lookups.Add(1)
	if err := sleepCtx(ctx, time.Duration(d.delay.Load())); err != nil {
		return nil, err
	}
	d.mu.RLock()
	defer d.mu.RUnlock()
	id, ok := d.ids[did]
	if !ok {
		return nil, identity.ErrDIDNotFound
	}
	return id, nil
}

func (d *tortureDirectory) LookupHandle(context.Context, syntax.Handle) (*identity.Identity, error) {
	return nil, identity.ErrHandleNotFound
}

func (d *tortureDirectory) Lookup(ctx context.Context, atid syntax.AtIdentifier) (*identity.Identity, error) {
	if did, err := atid.AsDID(); err == nil {
		return d.LookupDID(ctx, did)
	}
	return nil, identity.ErrHandleNotFound
}

func (d *tortureDirectory) Purge(context.Context, syntax.AtIdentifier) error {
	d.purges.Add(1)
	return nil
}

func sleepCtx(ctx context.Context, d time.Duration) error {
	if d <= 0 {
		return nil
	}
	t := time.NewTimer(d)
	defer t.Stop()
	select {
	case <-t.C:
		return nil
	case <-ctx.Done():
		return ctx.Err()
	}
}

// a knot that also plays every owner's pds. unlike fakeKnot it doesn't hold
// one lock across requests, so it isn't the bottleneck under load
type tortureKnot struct {
	srv  *httptest.Server
	host string
	did  syntax.DID
	priv atcrypto.PrivateKey
	git  *cgi.Handler
	root string

	mu      sync.RWMutex
	records map[string]map[string]any

	delay    atomic.Int64
	gitDelay atomic.Int64
	down     atomic.Bool
	gitDown  atomic.Bool
	xrpc     atomic.Int64
	fetches  atomic.Int64
	inflight atomic.Int64
	peak     atomic.Int64
	// getRecord and listRecords calls by collection
	reads sync.Map
}

func (k *tortureKnot) readsOf(collection string) int64 {
	n, ok := k.reads.Load(collection)
	if !ok {
		return 0
	}
	return n.(*atomic.Int64).Load()
}

func (k *tortureKnot) url() string { return k.srv.URL }

func (k *tortureKnot) put(repo syntax.DID, collection, rkey string, value any) {
	k.mu.Lock()
	defer k.mu.Unlock()
	key := repo.String() + "|" + collection
	if k.records[key] == nil {
		k.records[key] = map[string]any{}
	}
	k.records[key][rkey] = value
}

func (k *tortureKnot) erase(repo syntax.DID, collection, rkey string) {
	k.mu.Lock()
	defer k.mu.Unlock()
	delete(k.records[repo.String()+"|"+collection], rkey)
}

func (k *tortureKnot) get(repo, collection, rkey string) (any, bool) {
	k.mu.RLock()
	defer k.mu.RUnlock()
	v, ok := k.records[repo+"|"+collection][rkey]
	return v, ok
}

func (k *tortureKnot) serve(w http.ResponseWriter, r *http.Request) {
	if n := k.inflight.Add(1); n > k.peak.Load() {
		k.peak.Store(n)
	}
	defer k.inflight.Add(-1)
	if strings.HasPrefix(r.URL.Path, "/did:") {
		k.serveGit(w, r)
		return
	}
	k.xrpc.Add(1)
	if collection := r.URL.Query().Get("collection"); collection != "" {
		n, _ := k.reads.LoadOrStore(collection, new(atomic.Int64))
		n.(*atomic.Int64).Add(1)
	}
	if sleepCtx(r.Context(), time.Duration(k.delay.Load())) != nil {
		return
	}
	if k.down.Load() {
		http.Error(w, "boom", http.StatusInternalServerError)
		return
	}
	q := r.URL.Query()
	notFound := func() {
		w.WriteHeader(http.StatusBadRequest)
		json.NewEncoder(w).Encode(map[string]string{"error": "RecordNotFound"})
	}
	switch strings.TrimPrefix(r.URL.Path, "/xrpc/") {
	case "com.atproto.repo.getRecord":
		value, ok := k.get(q.Get("repo"), q.Get("collection"), q.Get("rkey"))
		if !ok {
			notFound()
			return
		}
		json.NewEncoder(w).Encode(map[string]any{"cid": "bafy", "value": value})
	case "com.atproto.repo.listRecords":
		k.mu.RLock()
		coll := k.records[q.Get("repo")+"|"+q.Get("collection")]
		rkeys := make([]string, 0, len(coll))
		for rkey := range coll {
			rkeys = append(rkeys, rkey)
		}
		k.mu.RUnlock()
		sort.Strings(rkeys)
		start, _ := strconv.Atoi(q.Get("cursor"))
		end := len(rkeys)
		if limit, err := strconv.Atoi(q.Get("limit")); err == nil {
			end = min(start+limit, end)
		}
		var records []map[string]any
		for _, rkey := range rkeys[min(start, end):end] {
			value, _ := k.get(q.Get("repo"), q.Get("collection"), rkey)
			records = append(records, map[string]any{"uri": "at://" + q.Get("repo") + "/" + q.Get("collection") + "/" + rkey, "cid": "bafy", "value": value})
		}
		res := map[string]any{"records": records}
		if end < len(rkeys) {
			res["cursor"] = strconv.Itoa(end)
		}
		json.NewEncoder(w).Encode(res)
	case org_tangled.GitGetBranchNSID:
		out, err := exec.Command("git", "-C", filepath.Join(k.root, q.Get("repo")), "rev-parse", "--verify", "refs/heads/"+q.Get("name")).Output()
		if err != nil {
			notFound()
			return
		}
		json.NewEncoder(w).Encode(map[string]any{"name": q.Get("name"), "hash": strings.TrimSpace(string(out))})
	case org_tangled.RepoListRecordVersionsNSID:
		at, err := syntax.ParseATURI(q.Get("uri"))
		if err != nil {
			notFound()
			return
		}
		value, ok := k.get(at.Authority().String(), at.Collection().String(), at.RecordKey().String())
		record, _ := value.(map[string]any)
		editor, _ := record["x-tngl-editor"].(string)
		if !ok || editor == "" {
			notFound()
			return
		}
		json.NewEncoder(w).Encode(map[string]any{"uri": q.Get("uri"), "versions": []map[string]string{{"changeId": "change0", "editor": editor, "createdAt": "2026-01-01T00:00:00Z"}}})
	default:
		http.NotFound(w, r)
	}
}

func (k *tortureKnot) serveGit(w http.ResponseWriter, r *http.Request) {
	if strings.HasSuffix(r.URL.Path, "/info/refs") {
		k.fetches.Add(1)
	}
	if sleepCtx(r.Context(), time.Duration(k.gitDelay.Load())) != nil {
		return
	}
	if k.gitDown.Load() {
		http.Error(w, "boom", http.StatusInternalServerError)
		return
	}
	k.git.ServeHTTP(w, r)
}

type tortureRepo struct {
	did   syntax.DID
	owner syntax.DID
	name  string
	knot  *tortureKnot
	// every commit sits on its own branch so it stays fetchable by sha
	shas []string
}

type tortureWorld struct {
	r   *tortureRun
	dir string
	js  *fakeJetstream
	hyd *fakeHydrant
	ids *tortureDirectory

	knots []*tortureKnot
	eng   *tortureEngine

	pdsMu sync.Mutex
	pds   map[syntax.DID]*tortureKnot

	// knobs read at boot
	maxJobs   int
	admission config.Admission
	qm        *quota.Manager
	// moves the repo retry clock forward, so backoffs fall due without waiting
	skew atomic.Int64
	// skips the identity cache, for scenarios that change a did doc mid run
	uncachedIDs bool

	s      *Spindle
	sp     atomic.Pointer[Spindle]
	api    *httptest.Server
	cancel context.CancelFunc
	done   chan error

	nextRepo atomic.Int64
}

func newTortureWorld(r *tortureRun) *tortureWorld {
	t := r.t
	t.Setenv("GIT_CONFIG_GLOBAL", os.DevNull)
	t.Setenv("GIT_CONFIG_SYSTEM", os.DevNull)
	t.Setenv("GIT_AUTHOR_NAME", "torture")
	t.Setenv("GIT_AUTHOR_EMAIL", "torture@tangled.org")
	t.Setenv("GIT_COMMITTER_NAME", "torture")
	t.Setenv("GIT_COMMITTER_EMAIL", "torture@tangled.org")
	gitExecPath(t)

	w := &tortureWorld{
		r:         r,
		dir:       t.TempDir(),
		ids:       &tortureDirectory{ids: map[syntax.DID]*identity.Identity{}},
		pds:       map[syntax.DID]*tortureKnot{},
		eng:       newTortureEngine(),
		maxJobs:   8,
		admission: config.AdmissionOpen,
	}
	w.js = newFakeJetstream(t)
	w.hyd = &fakeHydrant{}
	w.hyd.onTrack = func(did syntax.DID) {
		if w.hyd.repoStatus(did) != synced(did).Status {
			w.backfill(did)
		}
	}
	w.hyd.onResync = func(did syntax.DID) {
		if w.hyd.repoStatus(did) != "" {
			w.backfill(did)
		}
	}
	w.ids.put(identity.Identity{DID: testOwner})

	r.gauge("queued_jobs", func() float64 { return w.countRows("select count(*) from jobs") })
	r.gauge("pipelines", func() float64 { return w.countRows("select count(*) from pipelines") })
	r.gauge("repo_retries", func() float64 { return w.countRows("select count(*) from repo_retries") })
	r.gauge("db_mb", func() float64 {
		var total int64
		for _, suffix := range []string{"", "-wal", "-shm"} {
			if fi, err := os.Stat(w.dbPath() + suffix); err == nil {
				total += fi.Size()
			}
		}
		return float64(total) / (1 << 20)
	})
	r.gauge("engine_running", func() float64 { return float64(w.eng.running.Load()) })
	return w
}

func (w *tortureWorld) dbPath() string { return filepath.Join(w.dir, "spindle.db") }

func (w *tortureWorld) spindleDid() string {
	return config.Server{Hostname: faultHostname}.Did().String()
}

// the one place that reads the spindle from other goroutines, nil once it is stopped
func (w *tortureWorld) spindle() *Spindle { return w.sp.Load() }

// a missing table or a stopped spindle reads as NaN, which no ceiling check lets through
func (w *tortureWorld) countRows(query string) float64 {
	s := w.spindle()
	if s == nil {
		return math.NaN()
	}
	var n float64
	if err := s.db.QueryRow(query).Scan(&n); err != nil {
		return math.NaN()
	}
	return n
}

func (w *tortureWorld) addKnot() *tortureKnot {
	t := w.r.t
	priv, err := atcrypto.GeneratePrivateKeyP256()
	if err != nil {
		t.Fatal(err)
	}
	pub, err := priv.PublicKey()
	if err != nil {
		t.Fatal(err)
	}
	k := &tortureKnot{priv: priv, records: map[string]map[string]any{}}
	k.root = filepath.Join(w.dir, fmt.Sprintf("knot%d", len(w.knots)))
	if err := os.MkdirAll(k.root, 0o755); err != nil {
		t.Fatal(err)
	}
	k.git = &cgi.Handler{
		Path:       gitExecPath(t),
		Root:       "/",
		Env:        []string{"GIT_PROJECT_ROOT=" + k.root, "GIT_HTTP_EXPORT_ALL=1"},
		InheritEnv: []string{"PATH", "HOME", "GIT_CONFIG_GLOBAL", "GIT_CONFIG_SYSTEM"},
	}
	k.srv = httptest.NewServer(http.HandlerFunc(k.serve))
	t.Cleanup(k.srv.Close)
	u, _ := url.Parse(k.srv.URL)
	k.host = u.Host
	k.did = serviceauth.DidWeb(u.Host)
	w.ids.put(identity.Identity{
		DID:  k.did,
		Keys: map[string]identity.VerificationMethod{"atproto": {Type: "Multikey", PublicKeyMultibase: pub.Multibase()}},
	})
	w.knots = append(w.knots, k)
	return k
}

// a workflow file run by the torture engine, steps are its little command language
func tortureWorkflow(steps ...string) string {
	var b strings.Builder
	b.WriteString("engine: torture\nwhen:\n  - event: push\n    branch: main\nsteps:\n")
	for i, step := range steps {
		fmt.Fprintf(&b, "  - name: s%d\n    command: %q\n", i, step)
	}
	return b.String()
}

// git fast-import makes the whole history in one process, a commit per branch.
// with no commits the repo only has records, enough for membership load
func (w *tortureWorld) addRepo(k *tortureKnot, owner syntax.DID, commits int, workflows map[string]string) *tortureRepo {
	repo, err := w.tryAddRepo(k, owner, commits, workflows)
	if err != nil {
		w.r.t.Fatal(err)
	}
	return repo
}

// no t.Fatal in here, addRepos runs it off the test goroutine
func (w *tortureWorld) tryAddRepo(k *tortureKnot, owner syntax.DID, commits int, workflows map[string]string) (*tortureRepo, error) {
	n := w.nextRepo.Add(1)
	repo := &tortureRepo{did: syntax.DID(fmt.Sprintf("did:plc:torture%06d", n)), owner: owner, name: fmt.Sprintf("repo%d", n), knot: k}
	if commits > 0 {
		if err := w.addHistory(repo, commits, workflows); err != nil {
			return nil, err
		}
	}
	w.ids.put(identity.Identity{DID: repo.did, Services: map[string]identity.ServiceEndpoint{
		"tangled_knot": {Type: "TangledKnot", URL: k.url()},
	}})
	k.put(repo.did, org_tangled.RepoManifestNSID, knotclient.ManifestRkey, manifestRecord(owner, repo.name, w.spindleDid()))
	k.put(repo.did, org_tangled.GitRefsNSID, knotclient.RefsRkey, org_tangled.GitRefs{LexiconTypeID: org_tangled.GitRefsNSID, DefaultBranch: "main"})
	w.pdsOf(owner, k).declare(owner, repo)
	return repo, nil
}

// an owner's first repo picks the knot that plays their pds, later ones declare there too
func (w *tortureWorld) pdsOf(owner syntax.DID, k *tortureKnot) *tortureKnot {
	w.pdsMu.Lock()
	defer w.pdsMu.Unlock()
	if pds, ok := w.pds[owner]; ok {
		return pds
	}
	w.pds[owner] = k
	w.ids.put(identity.Identity{DID: owner, Services: map[string]identity.ServiceEndpoint{
		"atproto_pds": {Type: "AtprotoPersonalDataServer", URL: k.url()},
	}})
	return k
}

func (w *tortureWorld) addHistory(repo *tortureRepo, commits int, workflows map[string]string) error {
	k := repo.knot
	bare := filepath.Join(k.root, repo.did.String())
	gitCmd := func(stdin io.Reader, args ...string) error {
		cmd := exec.Command("git", append([]string{"-C", bare}, args...)...)
		cmd.Stdin = stdin
		if out, err := cmd.CombinedOutput(); err != nil {
			return fmt.Errorf("git %v: %w\n%s", args, err, out)
		}
		return nil
	}
	if err := os.MkdirAll(bare, 0o755); err != nil {
		return err
	}
	for _, args := range [][]string{
		{"init", "-q", "--bare", "-b", "main"},
		{"config", "uploadpack.allowFilter", "true"},
		{"config", "uploadpack.allowAnySHA1InWant", "true"},
	} {
		if err := gitCmd(nil, args...); err != nil {
			return err
		}
	}

	var stream bytes.Buffer
	names := make([]string, 0, len(workflows))
	for name := range workflows {
		names = append(names, name)
	}
	sort.Strings(names)
	blob := func(path, contents string) {
		fmt.Fprintf(&stream, "M 644 inline %s\ndata %d\n%s\n", path, len(contents), contents)
	}
	for i := 1; i <= commits; i++ {
		fmt.Fprintf(&stream, "commit refs/heads/c%d\nmark :%d\ncommitter t <t@t> %d +0000\ndata 2\nc\n", i, i, 1700000000+i)
		if i > 1 {
			fmt.Fprintf(&stream, "from :%d\n", i-1)
			blob("n", repo.did.String()+" "+strconv.Itoa(i))
		} else {
			blob("n", repo.did.String()+" 1")
			for _, name := range names {
				blob(".tangled/workflows/"+name, workflows[name])
			}
		}
	}
	marks := filepath.Join(bare, "torture-marks")
	if err := gitCmd(&stream, "fast-import", "--quiet", "--export-marks="+marks); err != nil {
		return err
	}
	raw, err := os.ReadFile(marks)
	if err != nil {
		return err
	}
	repo.shas = make([]string, commits)
	for _, line := range strings.Split(strings.TrimSpace(string(raw)), "\n") {
		mark, sha, _ := strings.Cut(line, " ")
		i, _ := strconv.Atoi(strings.TrimPrefix(mark, ":"))
		repo.shas[i-1] = sha
	}
	return gitCmd(nil, "update-ref", "refs/heads/main", repo.shas[commits-1])
}

func (k *tortureKnot) declare(owner syntax.DID, repo *tortureRepo) {
	k.put(owner, org_tangled.RepoDeclarationNSID, strings.ToLower(repo.name), org_tangled.RepoDeclaration{LexiconTypeID: org_tangled.RepoDeclarationNSID, Repo: repo.did.String()})
}

// repos in parallel, git is most of the setup time
func (w *tortureWorld) addRepos(n int, pick func(i int) (*tortureKnot, syntax.DID), commits int, workflows map[string]string) []*tortureRepo {
	repos := make([]*tortureRepo, n)
	var wg sync.WaitGroup
	var firstErr atomic.Pointer[error]
	next := atomic.Int64{}
	for range 8 {
		wg.Go(func() {
			for {
				i := int(next.Add(1)) - 1
				if i >= n {
					return
				}
				k, owner := pick(i)
				repo, err := w.tryAddRepo(k, owner, commits, workflows)
				if err != nil {
					firstErr.CompareAndSwap(nil, &err)
					return
				}
				repos[i] = repo
			}
		})
	}
	wg.Wait()
	if err := firstErr.Load(); err != nil {
		w.r.t.Fatal(*err)
	}
	return repos
}

func (w *tortureWorld) emitManifest(repo *tortureRepo) int64 {
	value, _ := repo.knot.get(repo.did.String(), org_tangled.RepoManifestNSID, knotclient.ManifestRkey)
	return w.js.commit(repo.did, org_tangled.RepoManifestNSID, knotclient.ManifestRkey, jmodels.CommitOperationUpdate, value)
}

func (w *tortureWorld) emitDeclaration(repo *tortureRepo) int64 {
	record := org_tangled.RepoDeclaration{LexiconTypeID: org_tangled.RepoDeclarationNSID, Repo: repo.did.String()}
	return w.js.commit(repo.owner, org_tangled.RepoDeclarationNSID, strings.ToLower(repo.name), jmodels.CommitOperationCreate, record)
}

func (w *tortureWorld) emitCollaborator(repo *tortureRepo, who syntax.DID, op string) int64 {
	var record any
	if op != jmodels.CommitOperationDelete {
		record = map[string]string{"createdAt": "2026-01-01T00:00:00Z"}
	}
	return w.js.commit(repo.did, org_tangled.GraphCollaboratorNSID, who.String(), op, record)
}

// serves repos the way production learns of them, through jetstream
func (w *tortureWorld) seed(repos []*tortureRepo, within time.Duration) bool {
	var last int64
	for _, repo := range repos {
		w.emitDeclaration(repo)
		last = w.emitManifest(repo)
	}
	return w.r.waitFor(within, func() bool { return w.servedCount(repos) == len(repos) && w.s.jc.LastSeenUs() > last })
}

func (w *tortureWorld) servedCount(repos []*tortureRepo) int {
	n := 0
	for _, repo := range repos {
		if rows, err := w.s.db.ReposByDid(repo.did); err == nil && len(rows) > 0 {
			n++
		}
	}
	return n
}

func (w *tortureWorld) backfill(did syntax.DID) {
	w.hyd.setRepo(retrying(did))
	prefix := did.String() + "|"
	for _, k := range w.knots {
		k.mu.RLock()
		var events []tapc.RecordEventData
		for key, coll := range k.records {
			collection, ok := strings.CutPrefix(key, prefix)
			if !ok {
				continue
			}
			for rkey, value := range coll {
				raw, err := json.Marshal(value)
				if err != nil {
					panic(err)
				}
				events = append(events, tapc.RecordEventData{Did: did, Collection: syntax.NSID(collection), Rkey: syntax.RecordKey(rkey), Rev: "rev", Action: tapc.RecordCreateAction, Record: raw})
			}
		}
		k.mu.RUnlock()
		for _, e := range events {
			w.hyd.addEvent(e)
		}
	}
	w.hyd.setRepo(synced(did))
}

func (w *tortureWorld) boot() {
	t := w.r.t
	ctx := context.Background()
	d, err := db.Make(ctx, w.dbPath())
	if err != nil {
		t.Fatal(err)
	}
	// production defaults, so nothing reads a zero that a real deploy never has
	cfg := &config.Config{}
	if err := envconfig.ProcessWith(ctx, &envconfig.Config{
		Target:   cfg,
		Lookuper: envconfig.MapLookuper(map[string]string{"SPINDLE_SERVER_HOSTNAME": faultHostname}),
	}); err != nil {
		t.Fatal(err)
	}
	cfg.Server.ListenAddr = "127.0.0.1:0"
	cfg.Server.MetricsListenAddr = "127.0.0.1:0"
	cfg.Server.DBPath = w.dbPath()
	cfg.Server.RepoDir = filepath.Join(w.dir, "repos")
	cfg.Server.LogDir = filepath.Join(w.dir, "logs")
	cfg.Server.JetstreamEndpoint = w.js.url()
	cfg.Server.PlcUrl = "http://127.0.0.1:1"
	cfg.Server.Hydrant = config.Hydrant{Dir: shortTempDir(t)}
	cfg.Server.Dev = true
	cfg.Server.Owner = testOwner.String()
	cfg.Server.Admission = w.admission
	cfg.Server.MaxJobCount = w.maxJobs
	cfg.ArtifactStores.Disk.Dir = filepath.Join(w.dir, "artifacts")
	for _, dir := range []string{cfg.Server.RepoDir, cfg.Server.LogDir, cfg.ArtifactStores.Disk.Dir} {
		if err := os.MkdirAll(dir, 0o755); err != nil {
			t.Fatal(err)
		}
	}

	connects := w.js.connects()
	s, err := New(ctx, cfg, d, map[string]models.Engine{"torture": w.eng}, w.qm)
	if err != nil {
		t.Fatalf("New: %v", err)
	}
	// the same cache production puts in front of plc, so lookups count cold fetches
	var dir identity.Directory = identity.NewCacheDirectory(w.ids, 250_000, 24*time.Hour, 2*time.Minute, 5*time.Minute)
	if w.uncachedIDs {
		dir = w.ids
	}
	s.res = idresolver.NewMockResolver(dir)
	s.knots = knotclient.New(dir, knotclient.HTTPClient(true), true)
	s.verify = repoverify.New(s.res, true)
	s.backfill.start = w.hyd.start
	s.retries.now = func() time.Time { return time.Now().Add(time.Duration(w.skew.Load())) }
	w.s = s
	w.sp.Store(s)
	w.api = httptest.NewServer(s.Router())

	runCtx, cancel := context.WithCancel(ctx)
	w.cancel = cancel
	w.done = make(chan error, 1)
	go func() { w.done <- s.Start(runCtx) }()
	t.Cleanup(w.stop)
	if !w.r.waitFor(10*time.Second, func() bool { return w.js.connects() > connects }) {
		t.Fatal("jetstream never connected")
	}
}

// a clean shutdown, the db stays for the next boot
func (w *tortureWorld) stop() {
	if w.cancel == nil {
		return
	}
	w.api.Close()
	w.cancel()
	w.cancel = nil
	select {
	case err := <-w.done:
		if err != nil {
			w.r.t.Errorf("Start: %v", err)
		}
	case <-time.After(60 * time.Second):
		w.r.check("clean shutdown", false, "spindle did not stop within 60s")
	}
	w.sp.Store(nil)
	w.s.db.Close()
	w.s = nil
}

type notifyReply struct {
	status  int
	body    string
	elapsed time.Duration
}

func (w *tortureWorld) notifyBody(repo *tortureRepo, ref, oldSha, newSha string) []byte {
	actor := repo.owner.String()
	body, err := json.Marshal(org_tangled.EventNotifyEvent_Input{
		Repo: repo.did.String(),
		Event: &org_tangled.EventNotifyEvent_Input_Event{EventPush: &org_tangled.EventPush{
			Repo: repo.did.String(), Ref: ref, OldSha: oldSha, NewSha: newSha, Actor: &actor,
		}},
	})
	if err != nil {
		panic(err)
	}
	return body
}

// signs a fresh token like a knot does for every delivery
func (w *tortureWorld) token(k *tortureKnot) string {
	lxm := syntax.NSID(org_tangled.EventNotifyEventNSID)
	token, err := auth.SignServiceAuth(k.did, w.spindleDid(), time.Minute, &lxm, k.priv)
	if err != nil {
		panic(err)
	}
	return token
}

func (w *tortureWorld) post(ctx context.Context, client *http.Client, token string, body []byte) notifyReply {
	start := time.Now()
	req, err := http.NewRequestWithContext(ctx, http.MethodPost, w.api.URL+"/xrpc/"+org_tangled.EventNotifyEventNSID, bytes.NewReader(body))
	if err != nil {
		panic(err)
	}
	req.Header.Set("Content-Type", "application/json")
	req.Header.Set("Authorization", "Bearer "+token)
	resp, err := client.Do(req)
	if err != nil {
		return notifyReply{status: -1, body: err.Error(), elapsed: time.Since(start)}
	}
	defer resp.Body.Close()
	raw, _ := io.ReadAll(io.LimitReader(resp.Body, 4096))
	return notifyReply{status: resp.StatusCode, body: string(raw), elapsed: time.Since(start)}
}

func statusKind(status int) string {
	if status < 0 {
		return "transport"
	}
	return "http_" + strconv.Itoa(status)
}
