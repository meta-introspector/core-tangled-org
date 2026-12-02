package worker

import (
	"context"
	"database/sql"
	"encoding/base64"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"io/fs"
	"log/slog"
	"maps"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"slices"
	"strings"
	"sync"
	"testing"
	"time"

	"github.com/bluesky-social/indigo/atproto/atcrypto"
	"github.com/bluesky-social/indigo/atproto/auth"
	indigooauth "github.com/bluesky-social/indigo/atproto/auth/oauth"
	"github.com/bluesky-social/indigo/atproto/identity"
	"github.com/bluesky-social/indigo/atproto/syntax"
	"pgregory.net/rapid"

	"tangled.org/core/api/org_tangled"
	"tangled.org/core/migrator/api"
	"tangled.org/core/migrator/config"
	"tangled.org/core/migrator/crypto"
	"tangled.org/core/migrator/db"
	"tangled.org/core/migrator/gitserver"
	migratoroauth "tangled.org/core/migrator/oauth"
	"tangled.org/core/pbt"
	"tangled.org/core/xrpc/serviceauth"
)

const (
	secretPrefix = "ghp_pbt_secret_"
	handMadeDid  = "did:plc:handmade"
	foreignDid   = "did:plc:foreign"
	serviceURL   = "https://migrator.example.com"
)

var (
	pbtOwners = []string{"did:plc:alice", "did:plc:bob"}
	pbtNames  = []string{"alpha", "beta"}
)

type fault int

const (
	good fault = iota
	createUnavailable
	createLost
	sourceUnavailable
	githubExpired
	sourceOversize
	importFails
	writeUnavailable
	crashBeforeCreate
	crashAfterCreate
	crashWhileImporting
	crashAfterWrite
)

var faultNames = []string{"good", "createUnavailable", "createLost", "sourceUnavailable", "githubExpired", "sourceOversize",
	"importFails", "writeUnavailable", "crashBeforeCreate", "crashAfterCreate", "crashWhileImporting", "crashAfterWrite"}

func (f fault) String() string { return faultNames[f] }

type repoKey struct{ owner, name string }

type batchModel struct {
	id, owner, request string
	input              org_tangled.TempMigratorCreateTask_Input
	token              string
	jobs               []*jobModel
}

type jobModel struct {
	id      int64
	batch   *batchModel
	key     repoKey
	source  string
	private bool
	// the destination's visibility, where private is the source's
	privateTarget bool
	status        db.JobStatus
	attempts      int
	due           bool
	repoDid       string
	mirrored      bool
}

type knotRepo struct {
	did, source string
	owner       string
	private     bool
	job         *jobModel
	state       string
	polls       int
}

type fakeNet struct {
	mu        sync.Mutex
	knotDid   string
	pocketAud string
	git       http.Handler
	ownerKeys map[string]atcrypto.PrivateKey
	job       *jobModel
	fault     fault
	repos     map[repoKey]*knotRepo
	decls     map[repoKey]string
	pocket    map[repoKey]string
	made      int
	urls      map[string]*jobModel
	broken    []string
}

func (n *fakeNet) expect(ok bool, format string, args ...any) bool {
	if !ok {
		n.broken = append(n.broken, fmt.Sprintf(format, args...))
	}
	return ok
}

func (n *fakeNet) servePDS(w http.ResponseWriter, r *http.Request)    { n.serve(w, r, true) }
func (n *fakeNet) serveRemote(w http.ResponseWriter, r *http.Request) { n.serve(w, r, false) }

type serviceClaims struct{ Iss, Aud, Lxm string }

func claimsOf(r *http.Request) serviceClaims {
	var claims serviceClaims
	if parts := strings.Split(strings.TrimPrefix(r.Header.Get("Authorization"), "Bearer "), "."); len(parts) == 3 {
		raw, _ := base64.RawURLEncoding.DecodeString(parts[1])
		_ = json.Unmarshal(raw, &claims)
	}
	return claims
}

func (n *fakeNet) serve(w http.ResponseWriter, r *http.Request, fromPDS bool) {
	n.mu.Lock()
	defer n.mu.Unlock()
	w.Header().Set("Content-Type", "application/json")
	body, _ := io.ReadAll(r.Body)
	if strings.HasPrefix(r.URL.Path, "/repos/") {
		n.github(w, r)
		return
	}
	seen := fmt.Sprint(r.URL, r.Header, string(body))
	n.expect(!strings.Contains(seen, secretPrefix), "a github token reached %s", r.URL.Path)
	owner, pds := strings.CutPrefix(r.Header.Get("Authorization"), "DPoP pds-token-")
	n.expect(pds == fromPDS && (fromPDS == strings.HasPrefix(r.URL.Path, "/xrpc/com.atproto.")), "%s went to the wrong service", r.URL.Path)
	if fromPDS {
		n.expect(r.Header.Get("Atproto-Proxy") == "", "the pds was asked to proxy %s", r.URL.Path)
		for _, repo := range n.repos {
			n.expect(!repo.private || !strings.Contains(seen, repo.did), "the pds saw private repo %s in %s", repo.did, r.URL.Path)
		}
		if n.job != nil {
			n.expect(owner == n.job.key.owner, "job %d acted on the pds of %s", n.job.id, owner)
			n.expect(!n.job.privateTarget || !strings.HasPrefix(r.URL.Path, "/xrpc/com.atproto.repo."), "private target job %d touched the pds with %s", n.job.id, r.URL.Path)
		}
	}
	write := func(v any) { _ = json.NewEncoder(w).Encode(v) }
	switch r.URL.Path {
	case "/xrpc/com.atproto.server.getServiceAuth":
		aud, lxm := r.URL.Query().Get("aud"), r.URL.Query().Get("lxm")
		n.expect(slices.Contains([]string{
			n.knotDid + " " + org_tangled.RepoCreateRepoNSID,
			n.knotDid + "#tangled_knot " + org_tangled.RepoGetImportStatusNSID,
			n.pocketAud + " com.bad-example.pocket.getRecord",
			n.pocketAud + " com.bad-example.pocket.putRecord",
			"did:web:migrator.example.com " + org_tangled.RepoCreateRepoNSID,
		}, aud+" "+lxm), "service token for %s scoped to %s", aud, lxm)
		method := syntax.NSID(lxm)
		token, err := auth.SignServiceAuth(syntax.DID(owner), aud, time.Minute, &method, n.ownerKeys[owner])
		if !n.expect(pds && err == nil, "service token for %q: %v", owner, err) {
			w.WriteHeader(http.StatusUnauthorized)
			return
		}
		write(map[string]string{"token": token})
	case "/xrpc/com.bad-example.pocket.getRecord", "/xrpc/com.bad-example.pocket.putRecord":
		n.pocketCall(w, r, body)
	case "/xrpc/" + org_tangled.KnotDescribeKnotNSID:
		write(org_tangled.KnotDescribeKnot_Output{Did: n.knotDid, Version: "v1", Capabilities: []string{"knot-private-repos"}})
	case "/xrpc/" + org_tangled.RepoCreateRepoNSID:
		n.create(w, r, body)
	case "/xrpc/" + org_tangled.RepoGetImportStatusNSID:
		repo := n.byDid(r.URL.Query().Get("repo"))
		claims := claimsOf(r)
		if repo != nil && repo.private {
			n.expect(claims.Iss == repo.owner && claims.Aud == n.knotDid+"#tangled_knot" && claims.Lxm == org_tangled.RepoGetImportStatusNSID, "private status of %s polled as %+v", repo.did, claims)
		}
		if repo == nil || (repo.private && claims.Iss != repo.owner) {
			w.WriteHeader(http.StatusNotFound)
			_, _ = w.Write([]byte(`{"error":"RepoNotFound"}`))
			return
		}
		if repo.state == migratoroauth.ImportFetching {
			if repo.polls++; repo.polls >= 2 {
				repo.state = n.finish(repo)
			}
		}
		write(org_tangled.RepoGetImportStatus_Output{Status: &repo.state})
	case "/xrpc/com.atproto.repo.getRecord":
		q := r.URL.Query()
		key := repoKey{q.Get("repo"), q.Get("rkey")}
		n.expect(pds && key.owner == owner && q.Get("collection") == org_tangled.RepoDeclarationNSID, "read %v as %s", key, owner)
		if n.decls[key] == "" {
			w.WriteHeader(http.StatusNotFound)
			return
		}
		write(map[string]any{"value": map[string]string{"repo": n.decls[key]}})
	case "/xrpc/com.atproto.repo.createRecord":
		var in struct {
			Repo, Rkey, Collection string
			Record                 org_tangled.RepoDeclaration
		}
		_ = json.Unmarshal(body, &in)
		key := repoKey{in.Repo, in.Rkey}
		repo := n.repos[key]
		ok := n.expect(pds && key.owner == owner && in.Collection == org_tangled.RepoDeclarationNSID, "wrote %v as %s", key, owner) &&
			n.expect(n.decls[key] == "", "overwrote the declaration of %v (%s) with %s", key, n.decls[key], in.Record.Repo) &&
			n.expect(repo != nil && repo.did == in.Record.Repo && repo.state == migratoroauth.ImportPresent && !repo.private, "declared %s for %v on the pds before its import landed, for another repo or for a private one", in.Record.Repo, key) &&
			n.expect(n.job != nil && repo.job != nil && repo.job.key == key && db.SameSource(repo.job.source, n.job.source), "declared a repo job %v didn't import", n.job)
		if !ok {
			w.WriteHeader(http.StatusConflict)
			return
		}
		if n.fault == writeUnavailable {
			w.WriteHeader(http.StatusServiceUnavailable)
			return
		}
		n.decls[key] = in.Record.Repo
		write(map[string]string{"uri": "at://" + key.owner + "/" + in.Collection + "/" + key.name, "cid": "bafyreie5737gdxlw5i64vzichcalba3z2v5n6icifvx5xytvske7mr3hpm"})
	default:
		n.expect(false, "unexpected request %s", r.URL.Path)
		w.WriteHeader(http.StatusNotFound)
	}
}

func (n *fakeNet) finish(repo *knotRepo) string {
	if n.fault == importFails {
		return migratoroauth.ImportFailed
	}
	if strings.HasPrefix(repo.source, serviceURL) && fetchMirror(n.git, repo.source).Code != http.StatusOK {
		return migratoroauth.ImportFailed
	}
	return migratoroauth.ImportPresent
}

func (n *fakeNet) byDid(did string) *knotRepo {
	for _, repo := range n.repos {
		if repo.did == did {
			return repo
		}
	}
	return nil
}

func (n *fakeNet) create(w http.ResponseWriter, r *http.Request, body []byte) {
	var in org_tangled.RepoCreateRepo_Input
	claims := claimsOf(r)
	j := n.job
	if !n.expect(j != nil && json.Unmarshal(body, &in) == nil && in.Source != nil && in.Source.RepoDefs_SourceExternal != nil, "create without a job or a source") ||
		!n.expect(claims.Iss == j.key.owner && claims.Aud == n.knotDid && claims.Lxm == org_tangled.RepoCreateRepoNSID && in.Name == j.key.name, "job %d created %q as %+v", j.id, in.Name, claims) {
		w.WriteHeader(http.StatusBadRequest)
		return
	}
	source := in.Source.RepoDefs_SourceExternal.Uri
	private := in.Private != nil && *in.Private
	n.expect(private == j.privateTarget, "job %d asked for a private=%v repo", j.id, private)
	if j.private {
		got := fetchMirror(n.git, source)
		n.urls[source] = j
		n.expect(strings.HasPrefix(source, serviceURL+"/git/") && strings.HasSuffix(source, "/"+j.key.name+".git"), "private source %q isn't a capability url", source)
		n.expect(got.Code == http.StatusOK && got.Body.String() == j.source, "capability for job %d served %d %q", j.id, got.Code, got.Body.String())
		n.expect(fetchMirror(n.git, strings.TrimSuffix(source, j.key.name+".git")+"other.git").Code == http.StatusNotFound, "capability served another name")
	} else {
		n.expect(source == j.source, "public source rewritten to %q", source)
	}
	if n.fault == createUnavailable {
		w.WriteHeader(http.StatusServiceUnavailable)
		return
	}
	key := j.key
	repo := n.repos[key]
	switch {
	case repo == nil:
		for _, other := range n.repos {
			n.expect(other.job != j, "job %d made a second repo while %s stands", j.id, other.did)
		}
		n.made++
		repo = &knotRepo{did: fmt.Sprintf("did:plc:repo%03d", n.made), source: source, owner: key.owner, private: private, job: j, state: migratoroauth.ImportFetching}
		n.repos[key] = repo
	case repo.private != private:
		w.WriteHeader(http.StatusConflict)
		_, _ = w.Write([]byte(`{"error":"Conflict"}`))
		return
	case repo.state == migratoroauth.ImportFailed:
		repo.source, repo.job, repo.state, repo.polls = source, j, migratoroauth.ImportFetching, 0
	case repo.source != source:
		w.WriteHeader(http.StatusConflict)
		_, _ = w.Write([]byte(`{"error":"Conflict"}`))
		return
	}
	if n.fault == createLost {
		conn, _, err := w.(http.Hijacker).Hijack()
		if err == nil {
			conn.Close()
		}
		return
	}
	write := repo.did
	_ = json.NewEncoder(w).Encode(org_tangled.RepoCreateRepo_Output{Did: &write})
}

func (n *fakeNet) pocketCall(w http.ResponseWriter, r *http.Request, body []byte) {
	claims, j := claimsOf(r), n.job
	method := strings.TrimPrefix(r.URL.Path, "/xrpc/")
	if !n.expect(j != nil && j.privateTarget && claims.Iss == j.key.owner && claims.Aud == n.pocketAud && claims.Lxm == method, "pocket %s called as %+v for job %v", method, claims, j) {
		w.WriteHeader(http.StatusUnauthorized)
		return
	}
	if method == "com.bad-example.pocket.getRecord" {
		q := r.URL.Query()
		key := repoKey{j.key.owner, q.Get("rkey")}
		n.expect(q.Get("collection") == org_tangled.RepoDeclarationNSID, "pocket read of %s", q.Get("collection"))
		if n.pocket[key] == "" {
			w.WriteHeader(http.StatusNotFound)
			_, _ = w.Write([]byte(`{"error":"RecordNotFound"}`))
			return
		}
		_ = json.NewEncoder(w).Encode(map[string]any{"value": map[string]string{"repo": n.pocket[key]}})
		return
	}
	var in struct {
		Rkey, Collection string
		Record           org_tangled.RepoDeclaration
	}
	_ = json.Unmarshal(body, &in)
	key := repoKey{j.key.owner, in.Rkey}
	repo := n.repos[key]
	ok := n.expect(in.Collection == org_tangled.RepoDeclarationNSID && key == j.key, "pocket write of %s/%v", in.Collection, key) &&
		n.expect(n.pocket[key] == "", "overwrote the pocket declaration of %v (%s) with %s", key, n.pocket[key], in.Record.Repo) &&
		n.expect(repo != nil && repo.did == in.Record.Repo && repo.state == migratoroauth.ImportPresent && repo.private, "pocket declared %s for %v before its import landed or for another repo", in.Record.Repo, key) &&
		n.expect(repo.job != nil && db.SameSource(repo.job.source, j.source), "pocket declared a repo job %d didn't import", j.id)
	if !ok {
		w.WriteHeader(http.StatusConflict)
		return
	}
	if n.fault == writeUnavailable {
		w.WriteHeader(http.StatusServiceUnavailable)
		return
	}
	n.pocket[key] = in.Record.Repo
	_ = json.NewEncoder(w).Encode(map[string]string{"rev": "3l"})
}

func (n *fakeNet) github(w http.ResponseWriter, r *http.Request) {
	j := n.job
	if !n.expect(j != nil, "github probed outside a job") {
		w.WriteHeader(http.StatusInternalServerError)
		return
	}
	want := ""
	if j.private {
		want = "Bearer " + j.batch.token
	}
	n.expect(r.Header.Get("Authorization") == want, "github probe for job %d sent %q", j.id, r.Header.Get("Authorization"))
	switch n.fault {
	case githubExpired:
		w.WriteHeader(http.StatusUnauthorized)
	case sourceOversize:
		_ = json.NewEncoder(w).Encode(map[string]int{"size": 1 << 20})
	default:
		_ = json.NewEncoder(w).Encode(map[string]int{"size": 1})
	}
}

type netRunner struct{ net *fakeNet }

func (netRunner) LookPath(string) (string, error) { return "", errors.New("not installed") }

func (r netRunner) Run(_ context.Context, _ string, env []string, tool string, args ...string) (string, error) {
	n := r.net
	n.mu.Lock()
	defer n.mu.Unlock()
	j := n.job
	credential := ""
	for _, kv := range env {
		if v, ok := strings.CutPrefix(kv, "MIGRATOR_ASKPASS_TOKEN="); ok {
			credential = v
		}
	}
	want := ""
	if j.private {
		want = j.batch.token
	}
	n.expect(credential == want, "job %d ran git with credential %q", j.id, credential)
	switch n.fault {
	case githubExpired:
		return "fatal: Authentication failed for '" + j.source + "'", errors.New("exit status 128")
	case sourceUnavailable:
		return "", fmt.Errorf("github answered 502 to %s", credential)
	}
	if args[0] == "clone" {
		n.expect(j.private && len(args) == 4 && args[2] == j.source, "unexpected clone %v", args)
		return "", stageMirror(args[3], j.source)
	}
	n.expect(!j.private && args[0] == "ls-remote" && args[len(args)-1] == j.source, "unexpected git %v", args)
	return "", nil
}

// panics stand in for the process dying at these points
type crashingKnot struct {
	KnotClient
	net *fakeNet
}

func (k crashingKnot) crash(at fault) {
	k.net.mu.Lock()
	hit := k.net.fault == at
	k.net.mu.Unlock()
	if hit {
		panic(jobCrash)
	}
}

func (k crashingKnot) CreateRepo(ctx context.Context, ownerDid, knotDid, name, description, sourceURL string, privateTarget bool) (string, error) {
	k.crash(crashBeforeCreate)
	did, err := k.KnotClient.CreateRepo(ctx, ownerDid, knotDid, name, description, sourceURL, privateTarget)
	if err == nil {
		k.crash(crashAfterCreate)
	}
	return did, err
}

func (k crashingKnot) ImportStatus(ctx context.Context, ownerDid, knotDid, repoDid string, privateTarget bool) (string, error) {
	k.crash(crashWhileImporting)
	return k.KnotClient.ImportStatus(ctx, ownerDid, knotDid, repoDid, privateTarget)
}

func (k crashingKnot) PutRepoRecord(ctx context.Context, ownerDid, name, repoDid string, privateTarget bool) error {
	err := k.KnotClient.PutRepoRecord(ctx, ownerDid, name, repoDid, privateTarget)
	if err == nil {
		k.crash(crashAfterWrite)
	}
	return err
}

type lockedWriter struct {
	mu  sync.Mutex
	buf strings.Builder
}

func (w *lockedWriter) Write(p []byte) (int, error) {
	w.mu.Lock()
	defer w.mu.Unlock()
	return w.buf.Write(p)
}

type migratorWorld struct {
	cfg      *config.Config
	db       *db.DB
	net      *fakeNet
	server   *httptest.Server
	pds      *httptest.Server
	dir      *identity.MockDirectory
	logs     *lockedWriter
	logger   *slog.Logger
	pool     *WorkerPool
	api      http.Handler
	batches  []*batchModel
	jobs     map[int64]*jobModel
	requests int
	tokens   int
}

func newMigratorWorld(t *rapid.T, template, scratch string) *migratorWorld {
	path := filepath.Join(scratch, "migrator.db")
	raw, err := os.ReadFile(template)
	if err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(path, raw, 0600); err != nil {
		t.Fatal(err)
	}
	database, err := db.Make(context.Background(), path)
	if err != nil {
		t.Fatal(err)
	}
	serviceKey, _ := atcrypto.GeneratePrivateKeyP256()
	cfg := &config.Config{
		Hostname: "migrator.example.com", PrivateKey: serviceKey.Multibase(),
		MasterKey: base64.StdEncoding.EncodeToString(make([]byte, 32)), WorkDir: filepath.Join(scratch, "work"),
		JobTimeout: 30 * time.Second, MaxPackBytes: 1 << 20, GitHubHost: "github.com",
		// needed for indigo's oauth client to reach the loopback pds
		AllowPrivateNetworks: true,
	}
	if err := cfg.Validate(); err != nil {
		t.Fatal(err)
	}
	w := &migratorWorld{cfg: cfg, db: database, dir: identity.NewMockDirectory(), logs: &lockedWriter{}, jobs: map[int64]*jobModel{}}
	w.logger = slog.New(slog.NewTextHandler(w.logs, nil))
	w.net = &fakeNet{git: gitserver.New(database, cfg), ownerKeys: map[string]atcrypto.PrivateKey{}, pocketAud: cfg.PocketServiceDid + "#tangled_pocket",
		repos: map[repoKey]*knotRepo{}, decls: map[repoKey]string{}, pocket: map[repoKey]string{}, urls: map[string]*jobModel{}}
	w.server = httptest.NewTLSServer(http.HandlerFunc(w.net.serveRemote))
	w.pds = httptest.NewServer(http.HandlerFunc(w.net.servePDS))
	cfg.BobbinURL = w.server.URL
	w.net.knotDid = "did:web:" + strings.ReplaceAll(strings.TrimPrefix(w.server.URL, "https://"), ":", "%3A")
	store := migratoroauth.NewStore(database, cfg.ParsedMasterKey)
	for _, owner := range pbtOwners {
		key, _ := atcrypto.GeneratePrivateKeyP256()
		dpop, _ := atcrypto.GeneratePrivateKeyP256()
		public, _ := key.PublicKey()
		w.net.ownerKeys[owner] = key
		w.dir.Insert(identity.Identity{
			DID:      syntax.DID(owner),
			Keys:     map[string]identity.VerificationMethod{"atproto": {Type: "Multikey", PublicKeyMultibase: public.Multibase()}},
			Services: map[string]identity.ServiceEndpoint{"atproto_pds": {Type: "AtprotoPersonalDataServer", URL: w.pds.URL}},
		})
		if err := store.SaveSession(context.Background(), indigooauth.ClientSessionData{
			AccountDID: syntax.DID(owner), SessionID: "session", HostURL: w.pds.URL, AuthServerURL: w.pds.URL,
			AuthServerTokenEndpoint: w.pds.URL + "/oauth/token", AccessToken: "pds-token-" + owner, RefreshToken: "refresh",
			Scopes: []string{
				"atproto",
				"rpc:" + org_tangled.RepoCreateRepoNSID + "?aud=*",
				"rpc:" + org_tangled.RepoGetImportStatusNSID + "?aud=*",
				"repo:" + org_tangled.RepoDeclarationNSID + "?action=create",
				"rpc:com.bad-example.pocket.getRecord?aud=did:web:tangled.org%23tangled_pocket",
				"rpc:com.bad-example.pocket.putRecord?aud=did:web:tangled.org%23tangled_pocket",
			},
			DPoPPrivateKeyMultibase: dpop.Multibase(),
		}); err != nil {
			t.Fatal(err)
		}
	}
	w.boot(t)
	return w
}

func (w *migratorWorld) close() {
	w.server.Close()
	w.pds.Close()
	w.db.Close()
}

func (w *migratorWorld) boot(t *rapid.T) {
	client, err := migratoroauth.NewClient(w.cfg, w.db, w.dir, w.logger)
	if err != nil {
		t.Fatal(err)
	}
	pool, err := NewWorkerPool(w.db, w.cfg, nil, netRunner{w.net}, crashingKnot{client, w.net}, w.logger)
	if err != nil {
		t.Fatal(err)
	}
	pool.pollInterval = 0
	pool.githubAPIBase = w.server.URL
	if err := pool.startupRecovery(context.Background()); err != nil {
		t.Fatal(err)
	}
	w.pool = pool
	auth := serviceauth.NewServiceAuth(w.logger, w.dir, w.cfg.ServiceDid.String())
	w.api = api.NewServer(w.db, w.cfg, nil, auth, client, w.logger, nil, "").Routes()
}

func (w *migratorWorld) call(t *rapid.T, owner, method string, query string, body any) (int, []byte) {
	nsid := syntax.NSID(method)
	token, err := auth.SignServiceAuth(syntax.DID(owner), w.cfg.ServiceDid.String(), time.Minute, &nsid, w.net.ownerKeys[owner])
	if err != nil {
		t.Fatal(err)
	}
	verb, reader := http.MethodGet, io.Reader(nil)
	if body != nil {
		raw, _ := json.Marshal(body)
		verb, reader = http.MethodPost, strings.NewReader(string(raw))
	}
	req := httptest.NewRequest(verb, "/xrpc/"+method+query, reader)
	req.Header.Set("Content-Type", "application/json")
	req.Header.Set("Authorization", "Bearer "+token)
	rec := httptest.NewRecorder()
	w.api.ServeHTTP(rec, req)
	return rec.Code, rec.Body.Bytes()
}

func (w *migratorWorld) createTask(t *rapid.T) {
	owner := rapid.SampledFrom(pbtOwners).Draw(t, "owner")
	names := rapid.SliceOfNDistinct(rapid.SampledFrom(pbtNames), 1, 2, rapid.ID[string]).Draw(t, "names")
	w.requests++
	b := &batchModel{owner: owner, request: fmt.Sprintf("request-%d", w.requests)}
	b.input.RequestId = b.request
	anyPrivate := false
	for _, name := range names {
		private := rapid.Bool().Draw(t, "private")
		visibility := "private"
		if !private {
			visibility = rapid.SampledFrom([]string{"", "public", "private"}).Draw(t, "visibility")
		}
		fork := rapid.SampledFrom([]string{"", "-fork"}).Draw(t, "fork")
		source := fmt.Sprintf("https://github.com/%s%s/%s.git", strings.TrimPrefix(owner, "did:plc:"), fork, name)
		in := &org_tangled.TempMigratorDefs_NewJob{Name: name, KnotDid: w.net.knotDid, SourceUrl: source, Private: &private}
		if visibility != "" {
			in.Visibility = &visibility
		}
		b.input.Jobs = append(b.input.Jobs, in)
		anyPrivate = anyPrivate || private
	}
	if anyPrivate {
		w.tokens++
		b.token = fmt.Sprintf("%s%d", secretPrefix, w.tokens)
		token := b.token
		b.input.GithubToken = &token
	}
	code, raw := w.call(t, owner, org_tangled.TempMigratorCreateTaskNSID, "", &b.input)
	if slices.ContainsFunc(b.input.Jobs, func(in *org_tangled.TempMigratorDefs_NewJob) bool { return w.nameHeld(owner, in.Name, in.SourceUrl, 0) }) {
		if code != http.StatusConflict || !strings.Contains(string(raw), "NameInUse") {
			t.Fatalf("createTask into a held name answered %d %s", code, raw)
		}
		return
	}
	var task org_tangled.TempMigratorDefs_Task
	if code != http.StatusAccepted || json.Unmarshal(raw, &task) != nil || len(task.Jobs) != len(names) {
		t.Fatalf("createTask answered %d %s", code, raw)
	}
	b.id = task.Id
	for i, view := range task.Jobs {
		var id int64
		fmt.Sscan(view.Id, &id)
		in := b.input.Jobs[i]
		j := &jobModel{id: id, batch: b, key: repoKey{owner, in.Name}, source: in.SourceUrl, private: *in.Private, status: db.StatusQueued, due: true,
			privateTarget: in.Visibility != nil && *in.Visibility == "private"}
		b.jobs = append(b.jobs, j)
		w.jobs[id] = j
	}
	w.batches = append(w.batches, b)
}

func (w *migratorWorld) replayTask(t *rapid.T) {
	pbt.OnlyIf(t, len(w.batches) > 0, "no task to replay")
	b := rapid.SampledFrom(w.batches).Draw(t, "batch")
	code, raw := w.call(t, b.owner, org_tangled.TempMigratorCreateTaskNSID, "", &b.input)
	var task org_tangled.TempMigratorDefs_Task
	if code != http.StatusOK || json.Unmarshal(raw, &task) != nil || task.Id != b.id {
		t.Fatalf("replaying %s answered %d %s", b.id, code, raw)
	}
}

func (w *migratorWorld) view() *fakeNet {
	w.net.mu.Lock()
	defer w.net.mu.Unlock()
	copied := &fakeNet{repos: map[repoKey]*knotRepo{}, decls: maps.Clone(w.net.decls), pocket: maps.Clone(w.net.pocket)}
	for key, repo := range w.net.repos {
		c := *repo
		copied.repos[key] = &c
	}
	return copied
}

func (w *migratorWorld) adoptable(j *jobModel) string {
	for _, id := range slices.Backward(pbt.Sorted(w.jobs)) {
		k := w.jobs[id]
		if k.key == j.key && k.repoDid != "" && k.privateTarget == j.privateTarget && db.SameSource(k.source, j.source) {
			return k.repoDid
		}
	}
	return ""
}

func (w *migratorWorld) nameHeld(owner, name, source string, except int64) bool {
	for _, k := range w.jobs {
		if k.id != except && k.key == (repoKey{owner, name}) && k.status != db.StatusFailed && !db.SameSource(k.source, source) {
			return true
		}
	}
	return false
}

func (w *migratorWorld) sameSource(r *knotRepo, j *jobModel) bool {
	if r.private != j.privateTarget {
		return false
	}
	if j.private {
		return r.job == j
	}
	return r.source == j.source
}

type outcome struct {
	status   db.JobStatus
	repoDid  string
	mirrored bool
	crashed  bool
}

func (w *migratorWorld) predict(j *jobModel, f fault) outcome {
	v := w.view()
	o := outcome{repoDid: j.repoDid, mirrored: j.mirrored}
	end := func(s db.JobStatus) outcome { o.status = s; return o }
	retry := func() outcome {
		if j.attempts+1 < MaxAttempts {
			return end(db.StatusQueued)
		}
		return end(db.StatusFailed)
	}
	crash := func() outcome { o.crashed = true; return end(db.StatusQueued) }
	finish := func(r *knotRepo, fresh bool) string {
		if r.state != migratoroauth.ImportFetching {
			return r.state
		}
		if f == importFails || (r.job != nil && r.job != j && r.job.private && !fresh && fetchMirror(w.net.git, r.source).Code != http.StatusOK) {
			return migratoroauth.ImportFailed
		}
		return migratoroauth.ImportPresent
	}
	settle := func(state string) outcome {
		if state != migratoroauth.ImportPresent {
			return retry()
		}
		decls := v.decls
		if j.privateTarget {
			decls = v.pocket
		}
		switch decl := decls[j.key]; {
		case decl != "" && decl != o.repoDid:
			return retry()
		case decl == "" && f == writeUnavailable:
			return retry()
		case f == crashAfterWrite:
			return crash()
		}
		return end(db.StatusCompleted)
	}
	if j.private && j.batch.token == "" {
		return end(db.StatusAuthorizationRequired)
	}
	if o.repoDid != "" {
		if f == crashWhileImporting {
			return crash()
		}
		r := v.byDid(o.repoDid)
		if r == nil {
			return end(db.StatusFailed)
		}
		if r.state != migratoroauth.ImportFailed {
			return settle(finish(r, false))
		}
	}
	if !j.private || !j.mirrored {
		switch f {
		case sourceOversize:
			return end(db.StatusFailed)
		case githubExpired:
			return end(db.StatusAuthorizationRequired)
		case sourceUnavailable:
			return retry()
		}
		o.mirrored = j.private
	}
	if o.repoDid == "" {
		if did := w.adoptable(j); did != "" {
			if f == crashWhileImporting {
				return crash()
			}
			if r := v.byDid(did); r != nil && r.state != migratoroauth.ImportFailed {
				o.repoDid = did
				return settle(finish(r, false))
			}
		}
	}
	switch f {
	case crashBeforeCreate:
		return crash()
	case createUnavailable:
		return retry()
	}
	r := v.repos[j.key]
	if r != nil && (r.private != j.privateTarget || r.state != migratoroauth.ImportFailed) && !w.sameSource(r, j) {
		did := o.repoDid
		if did == "" {
			did = w.adoptable(j)
		}
		if did == "" {
			return end(db.StatusFailed)
		}
		if f == crashWhileImporting {
			return crash()
		}
		existing := v.byDid(did)
		if existing == nil {
			return retry()
		}
		o.repoDid = did
		return settle(finish(existing, false))
	}
	switch f {
	case createLost:
		return retry()
	case crashAfterCreate:
		return crash()
	}
	o.repoDid = "new"
	if r != nil {
		o.repoDid = r.did
	}
	if f == crashWhileImporting {
		return crash()
	}
	if r == nil {
		return settle(finish(&knotRepo{state: migratoroauth.ImportFetching}, true))
	}
	if r.state == migratoroauth.ImportFailed {
		r.state = migratoroauth.ImportFetching
		return settle(finish(r, true))
	}
	return settle(finish(r, false))
}

func (w *migratorWorld) step(t *rapid.T) {
	f := fault(rapid.IntRange(0, len(faultNames)-1).Draw(t, "fault"))
	if rapid.IntRange(0, 2).Draw(t, "smooth") == 0 {
		f = good
	}
	w.run(t, f)
}

func (w *migratorWorld) run(t *rapid.T, f fault) {
	ctx := context.Background()
	job, batch, err := w.db.ClaimNextQueuedJob(ctx)
	if err != nil {
		t.Fatal(err)
	}
	due := false
	for _, j := range w.jobs {
		due = due || (j.status == db.StatusQueued && j.due)
	}
	if job == nil {
		if due {
			t.Fatal("a due job wasn't claimed")
		}
		return
	}
	j := w.jobs[job.ID]
	if j == nil || j.status != db.StatusQueued || !j.due || batch.OwnerDid != j.key.owner {
		t.Fatalf("claimed job %d that isn't due (%+v)", job.ID, j)
	}
	want := w.predict(j, f)
	w.net.mu.Lock()
	w.net.job, w.net.fault = j, f
	w.net.mu.Unlock()
	crashed := func() (crashed bool) {
		defer func() {
			if r := recover(); r != nil {
				if r != jobCrash {
					panic(r)
				}
				crashed = true
			}
		}()
		w.pool.executeJob(ctx, job, batch)
		return false
	}()
	w.net.mu.Lock()
	w.net.job, w.net.fault = nil, good
	w.net.mu.Unlock()
	if crashed {
		w.restart(t)
	}
	j.attempts++
	got, _, err := w.db.GetJob(ctx, j.id)
	if err != nil {
		t.Fatal(err)
	}
	if want.repoDid == "new" {
		want.repoDid = got.RepoDid
	}
	if got.Status != want.status || got.RepoDid != want.repoDid || crashed != want.crashed {
		t.Fatalf("job %d under %s: got %s repo=%q crashed=%v error=%q, model wants %s repo=%q crashed=%v",
			j.id, f, got.Status, got.RepoDid, crashed, valueOrEmpty(got.Error), want.status, want.repoDid, want.crashed)
	}
	j.status, j.repoDid, j.mirrored, j.due = got.Status, got.RepoDid, want.mirrored, crashed
	if j.status.IsTerminal() {
		j.mirrored = false
		if !slices.ContainsFunc(j.batch.jobs, func(k *jobModel) bool { return !k.status.IsTerminal() }) {
			j.batch.token = ""
		}
	}
	// park retries until advance() because ScheduleJobRetry uses wall time
	if _, err := w.db.Exec(`update jobs set next_attempt_at = '2999-01-01T00:00:00Z' where id = ? and status = 'queued' and ? = 0`, j.id, crashed); err != nil {
		t.Fatal(err)
	}
}

func (w *migratorWorld) advance(t *rapid.T) {
	if _, err := w.db.Exec(`update jobs set next_attempt_at = '2000-01-01T00:00:00Z' where status = 'queued'`); err != nil {
		t.Fatal(err)
	}
	for _, j := range w.jobs {
		j.due = j.due || j.status == db.StatusQueued
	}
}

func (w *migratorWorld) expire(t *rapid.T) {
	live := slices.DeleteFunc(slices.Clone(w.batches), func(b *batchModel) bool { return b.token == "" })
	pbt.OnlyIf(t, len(live) > 0, "no credential to expire")
	b := rapid.SampledFrom(live).Draw(t, "batch")
	if _, err := w.db.Exec(`update batches set credential_expires_at = '2000-01-01T00:00:00Z' where id = ?`, b.id); err != nil {
		t.Fatal(err)
	}
	if _, err := w.db.ScrubExpiredCredentials(context.Background()); err != nil {
		t.Fatal(err)
	}
	b.token = ""
	for _, j := range b.jobs {
		if j.private && j.status == db.StatusQueued {
			j.status = db.StatusAuthorizationRequired
		}
	}
}

func (w *migratorWorld) retry(t *rapid.T) {
	var settled []*jobModel
	for _, id := range pbt.Sorted(w.jobs) {
		if w.jobs[id].status.CanRetry() {
			settled = append(settled, w.jobs[id])
		}
	}
	pbt.OnlyIf(t, len(settled) > 0, "nothing to retry")
	j := rapid.SampledFrom(settled).Draw(t, "job")
	caller := rapid.SampledFrom(pbtOwners).Draw(t, "caller")
	in := org_tangled.TempMigratorRetryJob_Input{TaskId: j.batch.id, JobId: fmt.Sprint(j.id)}
	fresh := rapid.Bool().Draw(t, "fresh token")
	if fresh {
		w.tokens++
		token := fmt.Sprintf("%s%d", secretPrefix, w.tokens)
		in.GithubToken = &token
	}
	code, raw := w.call(t, caller, org_tangled.TempMigratorRetryJobNSID, "", &in)
	switch {
	case caller != j.key.owner:
		if code != http.StatusNotFound {
			t.Fatalf("%s retried %s's job %d: %d %s", caller, j.key.owner, j.id, code, raw)
		}
	case j.private && !fresh && j.batch.token == "":
		if code != http.StatusBadRequest {
			t.Fatalf("private retry without a token answered %d %s", code, raw)
		}
	case w.nameHeld(j.key.owner, j.key.name, j.source, j.id):
		if code != http.StatusConflict || !strings.Contains(string(raw), "NameInUse") {
			t.Fatalf("retry into a held name answered %d %s", code, raw)
		}
	default:
		if code != http.StatusOK {
			t.Fatalf("retry of job %d answered %d %s", j.id, code, raw)
		}
		if fresh && j.private {
			j.batch.token = *in.GithubToken
		}
		j.status, j.attempts, j.due = db.StatusQueued, 0, true
	}
}

func (w *migratorWorld) restart(t *rapid.T) {
	w.boot(t)
	for _, j := range w.jobs {
		if j.status.IsTerminal() {
			j.mirrored = false
		}
	}
}

func (w *migratorWorld) deleteRepo(t *rapid.T) {
	key := repoKey{rapid.SampledFrom(pbtOwners).Draw(t, "owner"), rapid.SampledFrom(pbtNames).Draw(t, "name")}
	w.net.mu.Lock()
	defer w.net.mu.Unlock()
	pbt.OnlyIf(t, w.net.repos[key] != nil, "no repo to delete")
	for _, decls := range []map[repoKey]string{w.net.decls, w.net.pocket} {
		if decls[key] == w.net.repos[key].did {
			delete(decls, key)
		}
	}
	delete(w.net.repos, key)
}

func (w *migratorWorld) handMade(t *rapid.T) {
	key := repoKey{rapid.SampledFrom(pbtOwners).Draw(t, "owner"), rapid.SampledFrom(pbtNames).Draw(t, "name")}
	w.net.mu.Lock()
	defer w.net.mu.Unlock()
	pbt.OnlyIf(t, w.net.repos[key] == nil, "name taken")
	private := rapid.Bool().Draw(t, "private")
	w.net.repos[key] = &knotRepo{did: handMadeDid + key.owner[8:] + key.name, owner: key.owner, private: private, source: "https://example.com/elsewhere.git", state: migratoroauth.ImportPresent}
}

func (w *migratorWorld) foreignDeclaration(t *rapid.T) {
	key := repoKey{rapid.SampledFrom(pbtOwners).Draw(t, "owner"), rapid.SampledFrom(pbtNames).Draw(t, "name")}
	decls := w.net.decls
	if rapid.Bool().Draw(t, "in the pocket") {
		decls = w.net.pocket
	}
	w.net.mu.Lock()
	defer w.net.mu.Unlock()
	pbt.OnlyIf(t, decls[key] == "", "declared already")
	decls[key] = foreignDid
}

func (w *migratorWorld) check(t *rapid.T) {
	w.net.mu.Lock()
	broken := slices.Clone(w.net.broken)
	urls := maps.Clone(w.net.urls)
	for _, id := range pbt.Sorted(w.jobs) {
		j := w.jobs[id]
		repo := w.net.byDid(j.repoDid)
		if j.status != db.StatusCompleted || repo == nil {
			continue
		}
		if repo.job == nil || !db.SameSource(repo.job.source, j.source) {
			broken = append(broken, fmt.Sprintf("completed job %d from %s holds %s, which imports %s", j.id, j.source, repo.did, repo.source))
		}
		declared, other := w.net.decls, w.net.pocket
		if j.privateTarget {
			declared, other = other, declared
		}
		if repo.private != j.privateTarget || declared[j.key] != repo.did || other[j.key] == repo.did {
			broken = append(broken, fmt.Sprintf("completed job %d (private target %v) holds %s (private %v), declared %q here and %q there", j.id, j.privateTarget, repo.did, repo.private, declared[j.key], other[j.key]))
		}
	}
	w.net.mu.Unlock()
	if len(broken) > 0 {
		t.Fatalf("the fakes saw: %s", strings.Join(broken, "; "))
	}
	for _, owner := range pbtOwners {
		code, raw := w.call(t, owner, org_tangled.TempMigratorListTasksNSID, "?limit=100", nil)
		var listed org_tangled.TempMigratorListTasks_Output
		if code != http.StatusOK || json.Unmarshal(raw, &listed) != nil {
			t.Fatalf("listTasks for %s answered %d %s", owner, code, raw)
		}
		seen := map[string]bool{}
		for _, task := range listed.Tasks {
			seen[task.Id] = true
			w.compare(t, owner, task)
		}
		for _, b := range w.batches {
			if (b.owner == owner) != seen[b.id] {
				t.Fatalf("listTasks for %s shows %s=%v, owned by %s", owner, b.id, seen[b.id], b.owner)
			}
			code, raw := w.call(t, owner, org_tangled.TempMigratorGetTaskNSID, "?taskId="+b.id, nil)
			if b.owner != owner {
				if code != http.StatusNotFound {
					t.Fatalf("%s read %s's task: %d", owner, b.owner, code)
				}
				continue
			}
			var task org_tangled.TempMigratorDefs_Task
			if code != http.StatusOK || json.Unmarshal(raw, &task) != nil {
				t.Fatalf("getTask %s answered %d %s", b.id, code, raw)
			}
			w.compare(t, owner, &task)
		}
	}
	for _, b := range w.batches {
		var sealed sql.NullString
		if err := w.db.QueryRow(`select encrypted_token from batches where id = ?`, b.id).Scan(&sealed); err != nil {
			t.Fatal(err)
		}
		if !sealed.Valid {
			if b.token != "" {
				t.Fatalf("batch %s lost its token", b.id)
			}
			continue
		}
		plain, err := crypto.Decrypt(w.cfg.ParsedMasterKey, sealed.String, crypto.ComputeAAD(b.owner, b.id, b.request))
		if err != nil || plain != b.token {
			t.Fatalf("batch %s holds %q, model %q (%v)", b.id, plain, b.token, err)
		}
	}
	w.noSecrets(t)
	for _, source := range pbt.Sorted(urls) {
		j := urls[source]
		got := fetchMirror(w.net.git, source)
		if got.Code == http.StatusOK && (j.status.IsTerminal() || got.Body.String() != j.source) {
			t.Fatalf("capability of job %d (%s) still serves %q", j.id, j.status, got.Body.String())
		}
	}
}

func (w *migratorWorld) compare(t *rapid.T, owner string, task *org_tangled.TempMigratorDefs_Task) {
	if task.OwnerDid != owner {
		t.Fatalf("task %s of %s shown to %s", task.Id, task.OwnerDid, owner)
	}
	for _, view := range task.Jobs {
		var id int64
		fmt.Sscan(view.Id, &id)
		j := w.jobs[id]
		if j == nil || j.batch.id != task.Id || view.Status != string(j.status) || valueOrEmpty(view.RepoDid) != j.repoDid || int(view.Attempts) != j.attempts ||
			(valueOrEmpty(view.Visibility) == "private") != j.privateTarget {
			t.Fatalf("api shows job %s as %s repo=%q attempts=%d, model %+v", view.Id, view.Status, valueOrEmpty(view.RepoDid), view.Attempts, j)
		}
	}
}

func (w *migratorWorld) noSecrets(t *rapid.T) {
	for _, table := range []string{"batches", "jobs", "oauth_sessions", "oauth_requests"} {
		rows, err := w.db.Query(`select * from ` + table)
		if err != nil {
			t.Fatal(err)
		}
		cols, _ := rows.Columns()
		for rows.Next() {
			values := make([]sql.NullString, len(cols))
			ptrs := make([]any, len(cols))
			for i := range values {
				ptrs[i] = &values[i]
			}
			if err := rows.Scan(ptrs...); err != nil {
				t.Fatal(err)
			}
			for i, value := range values {
				if strings.Contains(value.String, secretPrefix) {
					t.Fatalf("%s.%s holds a github token in the clear", table, cols[i])
				}
			}
		}
		rows.Close()
	}
	_ = filepath.WalkDir(w.cfg.WorkDir, func(path string, entry fs.DirEntry, err error) error {
		if err == nil && !entry.IsDir() {
			if raw, _ := os.ReadFile(path); strings.Contains(string(raw), secretPrefix) {
				t.Fatalf("%s holds a github token", path)
			}
		}
		return nil
	})
	w.logs.mu.Lock()
	leaked := strings.Contains(w.logs.buf.String(), secretPrefix)
	w.logs.mu.Unlock()
	if leaked {
		t.Fatal("a github token reached the logs")
	}
}

func (w *migratorWorld) drain(t *rapid.T) {
	for range 6 * MaxAttempts * max(1, len(w.jobs)) {
		w.advance(t)
		w.run(t, good)
	}
	for _, id := range pbt.Sorted(w.jobs) {
		if j := w.jobs[id]; !j.status.IsTerminal() {
			t.Fatalf("job %d never settled: %+v", id, j)
		}
	}
	w.check(t)
}

func TestMigrationsMatchTheModel(t *testing.T) {
	scratch := t.TempDir()
	template := filepath.Join(scratch, "template.db")
	database, err := db.Make(context.Background(), template)
	if err != nil {
		t.Fatal(err)
	}
	database.Close()
	trusting := httptest.NewTLSServer(http.NotFoundHandler())
	original := http.DefaultTransport
	http.DefaultTransport = trusting.Client().Transport
	t.Cleanup(func() {
		http.DefaultTransport = original
		trusting.Close()
	})

	cases := 0
	pbt.Check(t, 30, func(t *rapid.T) {
		cases++
		dir := filepath.Join(scratch, fmt.Sprint(cases))
		if err := os.MkdirAll(dir, 0700); err != nil {
			t.Fatal(err)
		}
		defer os.RemoveAll(dir)
		w := newMigratorWorld(t, template, dir)
		defer w.close()
		actions := pbt.Weighted(pbt.Actions{
			"":            w.check,
			"createTask":  w.createTask,
			"replayTask":  w.replayTask,
			"step":        w.step,
			"advance":     w.advance,
			"expire":      w.expire,
			"retry":       w.retry,
			"restart":     w.restart,
			"deleteRepo":  w.deleteRepo,
			"handMade":    w.handMade,
			"declaration": w.foreignDeclaration,
		}, map[string]int{"createTask": 2, "step": 6, "advance": 2, "retry": 2})
		t.Repeat(pbt.Swarm(t, actions, 0.85))
		w.drain(t)
	})
}
