package spindle

import (
	"bytes"
	"context"
	"database/sql"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"log/slog"
	"net/http"
	"net/http/httptest"
	"net/url"
	"os"
	"reflect"
	"slices"
	"strings"
	"sync"
	"sync/atomic"
	"testing"
	"time"

	"github.com/bluesky-social/indigo/atproto/atcrypto"
	"github.com/bluesky-social/indigo/atproto/identity"
	"github.com/bluesky-social/indigo/atproto/syntax"
	"github.com/golang-jwt/jwt/v5"
	"github.com/gorilla/websocket"
	gossh "golang.org/x/crypto/ssh"
	"pgregory.net/rapid"
	"tangled.org/core/api/org_tangled"
	"tangled.org/core/pbt"
	"tangled.org/core/spindle/internal/authoritylease"
	"tangled.org/core/spindle/internal/repoaccess"
	"tangled.org/core/spindle/knotclient"
	"tangled.org/core/spindle/models"
	pipelinecodec "tangled.org/core/spindle/pipeline"
	"tangled.org/core/spindle/secrets"
	"tangled.org/core/tapc"
	"tangled.org/core/workflow"
	"tangled.org/core/xrpc/serviceauth"
)

const (
	accessMissingRepo  = syntax.DID("did:plc:accessmissingrepo")
	accessUnhostedRepo = syntax.DID("did:plc:accessunhostedrepo")
	accessAdmin        = syntax.DID("did:plc:accessadmin")
	accessSlowRepo     = syntax.DID("did:plc:accessslowrepo")
	accessSqueezer     = syntax.DID("did:plc:accesssqueezer")
	accessRepoB        = syntax.DID("did:plc:accessrepob")
)

// the admin runs this spindle but holds no repo role, so every repo answers it as a stranger
var accessPeople = []syntax.DID{testOwner, testNewOwner, testBob, testCarol, testDave, accessAdmin}

type accessTransport func(*http.Request) (*http.Response, error)

func (f accessTransport) RoundTrip(r *http.Request) (*http.Response, error) { return f(r) }

type accessScenario struct {
	env          *ensureEnv
	router       http.Handler
	keys         map[syntax.DID]atcrypto.PrivateKey
	owner        syntax.DID
	spindle      string
	private      bool
	deleted      bool
	down         bool
	pdsReads     int
	badReads     int
	vault        *accessVault
	knotAuth     map[string]*serviceauth.ServiceAuth
	declarer     syntax.DID
	banned       map[syntax.DID]bool
	seen         map[syntax.DID]publicView
	runs         map[syntax.DID]*runCounts
	ownerB       syntax.DID
	spindleB     string
	feed         []tapc.RecordEventData
	sequence     int
	clock        *modelClock
	plc          *plcOutage
	expiry       map[string]time.Time
	pdsLeaks     int
	bobKey       gossh.PublicKey
	debugRenew   func(context.Context) (time.Time, error)
	debugPrivate bool
	queue        []queuedRun
	running      *heldRun
	blocked      []models.PipelineId
	slow         *slowKnot
	verifier     *serviceauth.ServiceAuth
}

type heldRun struct {
	grant repoaccess.RunGrant
	run   queuedRun
}

type modelClock struct {
	mu sync.Mutex
	t  time.Time
}

func (c *modelClock) now() time.Time {
	c.mu.Lock()
	defer c.mu.Unlock()
	return c.t
}

func (c *modelClock) advance(d time.Duration) {
	c.mu.Lock()
	defer c.mu.Unlock()
	c.t = c.t.Add(d)
}

type plcOutage struct {
	identity.Directory
	down atomic.Bool
}

func (d *plcOutage) LookupDID(ctx context.Context, did syntax.DID) (*identity.Identity, error) {
	if (did == testRepoDid || did == accessRepoB) && d.down.Load() {
		return nil, fmt.Errorf("resolving %s: %w", did, identity.ErrDIDResolutionFailed)
	}
	return d.Directory.LookupDID(ctx, did)
}

type slowKnot struct {
	release chan struct{}
	arrived atomic.Int32
	done    sync.WaitGroup
}

type runCounts struct{ private, public int64 }

// what spindle may know of a public repo: the knot as of the last firehose event or refresh it applied
type publicView struct {
	served  bool
	owner   syntax.DID
	collabs map[syntax.DID]bool
}

type queuedRun struct {
	id       models.PipelineId
	repo     syntax.DID
	actor    syntax.DID
	coActor  syntax.DID
	owner    syntax.DID
	private  bool
	attempts int
}

type runOutcome int

const (
	runRefused runOutcome = iota
	runDeferred
	runAllowed
	runRefusedOrDeferred
)

func newAccessScenario(t *testing.T) *accessScenario {
	t.Helper()
	e := newEnsureEnv(t)
	e.s.l = slog.New(slog.DiscardHandler)
	e.s.rootCtx = context.Background()
	e.s.cfg.Server.Owner = accessAdmin.String()
	vault := &accessVault{Manager: e.s.vault}
	e.s.vault = vault
	m := &accessScenario{env: e, clock: &modelClock{t: time.Now()}, expiry: make(map[string]time.Time), owner: testOwner, spindle: e.spindleDid(), private: true,
		keys: make(map[syntax.DID]atcrypto.PrivateKey), vault: vault, knotAuth: make(map[string]*serviceauth.ServiceAuth),
		banned: make(map[syntax.DID]bool), seen: make(map[syntax.DID]publicView), ownerB: testOwner, spindleB: e.spindleDid(),
		runs: map[syntax.DID]*runCounts{testRepoDid: {}, accessRepoB: {}}}
	dir := e.s.res.Directory().(*identity.MockDirectory)
	spindle := syntax.DID(e.spindleDid())
	knot := serviceauth.DidWeb(e.knot.host())
	var spindleKey string
	for _, actor := range []syntax.DID{testOwner, testNewOwner, testBob, testCarol, testDave, testRepoDid, accessRepoB, accessMissingRepo, accessUnhostedRepo, accessAdmin, accessSqueezer, spindle, knot} {
		key, err := atcrypto.GeneratePrivateKeyP256()
		if err != nil {
			t.Fatal(err)
		}
		if actor == spindle {
			spindleKey = key.Multibase()
		}
		pub, err := key.PublicKey()
		if err != nil {
			t.Fatal(err)
		}
		ident, err := dir.LookupDID(context.Background(), actor)
		if err != nil {
			ident = &identity.Identity{DID: actor}
		}
		if actor == testBob {
			owner, err := dir.LookupDID(context.Background(), testOwner)
			if err != nil {
				t.Fatal(err)
			}
			ident.Services = owner.Services
		}
		if actor == accessMissingRepo || actor == accessUnhostedRepo || actor == accessRepoB {
			repo, err := dir.LookupDID(context.Background(), testRepoDid)
			if err != nil {
				t.Fatal(err)
			}
			ident.Services = repo.Services
		}
		ident.Keys = map[string]identity.VerificationMethod{
			"atproto": {Type: "Multikey", PublicKeyMultibase: pub.Multibase()},
		}
		// knot2 serves both services on its own did:web document
		if actor == knot {
			endpoint := "http://" + e.knot.host()
			ident.Services = map[string]identity.ServiceEndpoint{
				"tangled_knot": {Type: "TangledKnot", URL: endpoint},
				"atproto_pds":  {Type: "AtprotoPersonalDataServer", URL: endpoint},
			}
		}
		dir.Insert(*ident)
		m.keys[actor] = key
	}
	dir.Insert(identity.Identity{DID: accessSlowRepo, Services: map[string]identity.ServiceEndpoint{
		"tangled_knot": {Type: "TangledKnot", URL: "https://slow.test"},
	}})
	m.verifier = serviceauth.NewServiceAuth(e.s.l, dir, e.spindleDid())
	for _, repo := range []syntax.DID{testRepoDid, accessRepoB, accessMissingRepo, accessUnhostedRepo} {
		m.knotAuth[repo.String()] = serviceauth.NewServiceAuth(e.s.l, dir, repo.String())
	}
	m.bobKey = newSSHKey(t)
	(&debugKeyEnv{e}).giveKey(testBob, "k1", m.bobKey)
	e.knot.put(accessUnhostedRepo, org_tangled.RepoManifestNSID, knotclient.ManifestRkey, manifestRecord(testOwner, "unhosted", ""))
	signer, err := serviceauth.NewSigner(spindle, spindleKey)
	if err != nil {
		t.Fatal(err)
	}
	client := &http.Client{Transport: accessTransport(func(r *http.Request) (*http.Response, error) {
		w := httptest.NewRecorder()
		m.serveKnot(w, r)
		return w.Result(), nil
	})}
	m.plc = &plcOutage{Directory: dir}
	e.s.knots = knotclient.New(m.plc, client, true).SignedBy(signer)
	e.s.access = repoaccess.NewLive(e.s.db, e.s.knots, &e.s.cfg.Server, e.s, m.clock.now)
	m.router = e.s.XrpcRouter()
	m.writeManifest()
	m.serveB(t)
	return m
}

// the second repo is public from the start, so it reaches spindle through the firehose
func (m *accessScenario) serveB(t accessTest) {
	m.env.knot.put(accessRepoB, org_tangled.RepoManifestNSID, knotclient.ManifestRkey, manifestRecord(m.ownerB, "other", m.spindleB))
	m.env.knot.declare(m.ownerB, "other", accessRepoB)
	m.env.knot.put(accessRepoB, org_tangled.GraphCollaboratorNSID, testBob.String(), map[string]string{"createdAt": "2026-01-01T00:00:00Z"})
	m.backfill(t, accessRepoB)
}

func (m *accessScenario) backfill(t accessTest, repo syntax.DID) {
	for _, rec := range m.env.knot.recordsOf(repo) {
		if err := m.env.s.processEvent(context.Background(), tapc.Event{Type: tapc.EvtRecord, Record: &rec}); err != nil {
			t.Fatalf("applying public firehose event %s: %v", rec.Collection, err)
		}
	}
	m.observePublic(repo)
}

// a public repo's records go out on the firehose, which spindle may apply late, out of order, or never
func (m *accessScenario) emit(repo syntax.DID, collection, rkey string, action tapc.RecordAction) {
	if m.env.knot.repoPrivate(repo) {
		panic("a private repo's record reached the firehose")
	}
	var raw []byte
	if action != tapc.RecordDeleteAction {
		var err error
		if raw, err = json.Marshal(m.env.knot.record(repo, collection, rkey)); err != nil {
			panic(err)
		}
	}
	m.feed = append(m.feed, tapc.RecordEventData{Did: repo, Collection: syntax.NSID(collection), Rkey: syntax.RecordKey(rkey), Rev: "rev", Action: action, Record: raw, Live: true})
}

// each applied event makes spindle re-read the knot, so the promise is: the knot as of the last applied event or refresh
func (m *accessScenario) deliver(t accessTest, i int) {
	rec := m.feed[i]
	m.feed = slices.Delete(m.feed, i, i+1)
	known := m.seen[rec.Did].served
	err := m.env.s.processEvent(context.Background(), tapc.Event{Type: tapc.EvtRecord, Record: &rec})
	if !known && !m.namesThisSpindle(rec) {
		if err != nil {
			t.Fatalf("an event for a repo spindle doesn't serve failed: %v", err)
		}
		return
	}
	if m.unavailable() {
		return
	}
	if err != nil {
		t.Fatalf("applying %s for %s: %v", rec.Collection, rec.Did, err)
	}
	m.observePublic(rec.Did)
	m.probePublicMembers(t)
}

func (m *accessScenario) namesThisSpindle(rec tapc.RecordEventData) bool {
	if rec.Collection != org_tangled.RepoManifestNSID || rec.Action == tapc.RecordDeleteAction {
		return false
	}
	var manifest org_tangled.RepoManifest
	return json.Unmarshal(rec.Record, &manifest) == nil && manifest.Spindle != nil && *manifest.Spindle == m.env.spindleDid()
}

// what fixes a dropped event: the retry loop or a lookup refreshing the repo
func (m *accessScenario) refresh(t accessTest, repo syntax.DID) {
	err := m.env.s.RefreshRepo(context.Background(), repo)
	if m.unavailable() {
		return
	}
	if err != nil {
		t.Fatalf("refreshing %s: %v", repo, err)
	}
	m.observePublic(repo)
	m.probePublicMembers(t)
}

// every person against every public repo: the projection must match what spindle last applied
func (m *accessScenario) probePublicMembers(t accessTest) {
	const setting = org_tangled.SecretAddSecretNSID
	for _, repo := range []syntax.DID{testRepoDid, accessRepoB} {
		if _, public := m.seen[repo]; !public {
			continue
		}
		for _, actor := range accessPeople {
			m.probeSettingOn(t, repo, m.userToken(t, actor, setting), m.publicSetting(repo, actor))
		}
	}
}

func (m *accessScenario) setPublicMember(repo, actor syntax.DID, on bool) {
	action := tapc.RecordCreateAction
	if on {
		m.env.knot.put(repo, org_tangled.GraphCollaboratorNSID, actor.String(), map[string]string{"createdAt": "2026-01-01T00:00:00Z"})
	} else {
		m.env.knot.erase(repo, org_tangled.GraphCollaboratorNSID, actor.String())
		action = tapc.RecordDeleteAction
	}
	m.emit(repo, org_tangled.GraphCollaboratorNSID, actor.String(), action)
}

// knot2 refuses owner changes today, so a public transfer stands for a foster or migration reaching spindle
func (m *accessScenario) setPublicManifest(repo, owner syntax.DID, spindle string) {
	name := "other"
	if repo == testRepoDid {
		m.owner, m.spindle, name = owner, spindle, "secret"
		m.writeManifest()
	} else {
		m.ownerB, m.spindleB = owner, spindle
		m.env.knot.put(repo, org_tangled.RepoManifestNSID, knotclient.ManifestRkey, manifestRecord(owner, name, spindle))
	}
	m.env.knot.declare(owner, name, repo)
	m.emit(repo, org_tangled.RepoManifestNSID, knotclient.ManifestRkey, tapc.RecordUpdateAction)
}

func (m *accessScenario) setSpindle(repo syntax.DID, spindle string) {
	switch _, public := m.seen[repo]; {
	case !m.facts(repo).exists:
	case public:
		m.setPublicManifest(repo, m.facts(repo).owner, spindle)
	default:
		m.spindle = spindle
		m.writeManifest()
	}
}

func (m *accessScenario) deleteRepo(repo syntax.DID) {
	switch _, public := m.seen[repo]; {
	case !m.facts(repo).exists:
	case public:
		m.deletePublic(repo)
	default:
		m.env.knot.deleteRepo(testRepoDid)
		m.deleted = true
	}
}

func (m *accessScenario) deletePublic(repo syntax.DID) {
	m.env.knot.deleteRepo(repo)
	if repo == testRepoDid {
		m.deleted = true
	}
	m.emit(repo, org_tangled.RepoManifestNSID, knotclient.ManifestRkey, tapc.RecordDeleteAction)
}

func (m *accessScenario) servedNow(repo syntax.DID) bool {
	if view, public := m.seen[repo]; public {
		return view.served
	}
	return m.privateKnotView(repo).service == serving
}

// a request for a public repo spindle doesn't know makes it ask the knot, and learn the repo if it names this spindle
func (m *accessScenario) lookupRefreshes(repo syntax.DID) {
	if view, public := m.seen[repo]; !public || view.served || m.unavailable() {
		return
	}
	if f := m.facts(repo); f.exists && !f.private && f.spindle == m.env.spindleDid() {
		m.observePublic(repo)
	}
}

func (m *accessScenario) observePublic(repo syntax.DID) {
	f := m.facts(repo)
	if !f.exists {
		// a delete spindle saw wipes the repo's queued work
		m.queue = slices.DeleteFunc(m.queue, func(q queuedRun) bool { return q.repo == repo })
	}
	m.seen[repo] = publicView{served: f.exists && !f.private && f.spindle == m.env.spindleDid(), owner: f.owner, collabs: m.collaborators(repo)}
}

func (m *accessScenario) ownerOf(repo syntax.DID) syntax.DID {
	if repo == testRepoDid {
		return m.owner
	}
	return m.ownerB
}

func (m *accessScenario) writeManifest() {
	manifest := manifestRecord(m.owner, "secret", m.spindle)
	if m.private {
		manifest.Visibility = ptr("private")
	}
	m.env.knot.put(testRepoDid, org_tangled.RepoManifestNSID, knotclient.ManifestRkey, manifest)
}

func (m *accessScenario) setMember(actor syntax.DID, on bool) {
	if on {
		m.env.knot.put(testRepoDid, org_tangled.GraphCollaboratorNSID, actor.String(), map[string]string{"createdAt": "2026-01-01T00:00:00Z"})
	} else {
		m.env.knot.erase(testRepoDid, org_tangled.GraphCollaboratorNSID, actor.String())
	}
}

func (m *accessScenario) serveKnot(w http.ResponseWriter, r *http.Request) {
	q := r.URL.Query()
	if slow := m.slow; slow != nil && q.Get("repo") == accessSlowRepo.String() {
		slow.arrived.Add(1)
		<-slow.release
		http.Error(w, "knot unavailable", http.StatusServiceUnavailable)
		return
	}
	method := syntax.NSID(strings.TrimPrefix(r.URL.Path, "/xrpc/"))
	repo := q.Get("repo")
	if method == "com.atproto.sync.getRepoStatus" {
		repo = q.Get("did")
	}
	switch q.Get("collection") {
	case org_tangled.RepoDeclarationNSID, org_tangled.KeySshKeyNSID:
		if q.Get("collection") == org_tangled.RepoDeclarationNSID && q.Get("rkey") == "secret" {
			m.pdsReads++
		}
		if r.Header.Get("Authorization") != "" || strings.Contains(r.URL.String(), testRepoDid.String()) {
			m.pdsLeaks++
		}
		m.env.knot.serve(w, r)
		return
	}
	bearer, _ := strings.CutPrefix(r.Header.Get("Authorization"), "Bearer ")
	verifier := m.knotAuth[repo]
	if verifier == nil {
		m.badReads++
		http.Error(w, "unexpected knot audience", http.StatusBadRequest)
		return
	}
	issuer, err := verifier.Verify(r.Context(), bearer, method)
	if err != nil || issuer.String() != m.env.spindleDid() {
		m.badReads++
		http.Error(w, "invalid spindle token", http.StatusUnauthorized)
		return
	}
	if m.down {
		http.Error(w, "knot unavailable", http.StatusServiceUnavailable)
		return
	}
	if f := m.facts(syntax.DID(repo)); f.private && f.spindle != issuer.String() {
		w.WriteHeader(http.StatusNotFound)
		_ = json.NewEncoder(w).Encode(map[string]string{"error": "RepoNotFound"})
		return
	}
	m.env.knot.serve(w, r)
}

type accessTest interface{ Fatalf(string, ...any) }

// tokens are dated on the model clock the spindle reads, so they expire when the model says
func (m *accessScenario) sign(t accessTest, key atcrypto.PrivateKey, claims jwt.MapClaims, ttl time.Duration) string {
	exp := m.clock.now().Add(ttl)
	claims["exp"] = exp.Unix()
	token, err := jwt.NewWithClaims(jwt.GetSigningMethod("ES256"), claims).SignedString(key)
	if err != nil {
		t.Fatalf("signing token: %v", err)
	}
	m.expiry[token] = exp
	return token
}

func (m *accessScenario) userToken(t accessTest, actor syntax.DID, method syntax.NSID) string {
	return m.sign(t, m.keys[actor], jwt.MapClaims{"iss": actor.String(), "aud": m.env.spindleDid(), "lxm": method.String()}, time.Minute)
}

func (m *accessScenario) mint(t accessTest, actor syntax.DID, method syntax.NSID) string {
	return m.mintFor(t, actor, method, time.Minute)
}

func (m *accessScenario) mintFor(t accessTest, actor syntax.DID, method syntax.NSID, ttl time.Duration) string {
	return m.mintAt(t, testRepoDid, actor, method, ttl)
}

// the knot mints for a private repo's people only, and only towards the spindle its manifest names
func (m *accessScenario) mintAt(t accessTest, repo, actor syntax.DID, method syntax.NSID, ttl time.Duration) string {
	f := m.facts(repo)
	if m.down || !f.exists || f.spindle != m.env.spindleDid() || (f.private && actor != f.owner && !m.collaborator(repo, actor)) {
		return ""
	}
	return m.sign(t, m.keys[repo], jwt.MapClaims{"iss": repo.String(), "aud": f.spindle, "lxm": method.String(),
		"act": map[string]string{"sub": actor.String()}}, ttl)
}

func (m *accessScenario) live(token string) bool {
	exp, ok := m.expiry[token]
	return !ok || m.clock.now().Before(exp)
}

func (m *accessScenario) request(t accessTest, method syntax.NSID, repo syntax.DID, token string, fields map[string]any) *httptest.ResponseRecorder {
	path := "/" + method.String()
	verb := http.MethodGet
	var body io.Reader
	if fields == nil {
		path += "?" + url.Values{"repo": {repo.String()}}.Encode()
	} else {
		verb = http.MethodPost
		fields["repo"] = repo.String()
		b, err := json.Marshal(fields)
		if err != nil {
			t.Fatalf("marshaling %s: %v", method, err)
		}
		body = bytes.NewReader(b)
	}
	r := httptest.NewRequest(verb, path, body)
	if token != "" {
		r.Header.Set("Authorization", "Bearer "+token)
	}
	w := httptest.NewRecorder()
	m.router.ServeHTTP(w, r)
	return w
}

func (m *accessScenario) declare(t accessTest, actor syntax.DID) *httptest.ResponseRecorder {
	const method = org_tangled.CiDeclareRepoNSID
	return m.request(t, method, testRepoDid, m.userToken(t, actor, method), map[string]any{})
}

func assertAccessMissing(t accessTest, got, missing *httptest.ResponseRecorder) {
	if missing.Code != http.StatusNotFound {
		t.Fatalf("missing repo: %d %v %s", missing.Code, missing.Header(), missing.Body)
	}
	if got.Code != missing.Code || !reflect.DeepEqual(got.Header(), missing.Header()) || !bytes.Equal(got.Body.Bytes(), missing.Body.Bytes()) {
		t.Fatalf("denied repo: %d %v %s; missing: %d %v %s", got.Code, got.Header(), got.Body, missing.Code, missing.Header(), missing.Body)
	}
}

func TestHeldPrivateReadTokenCannotOutliveMembership(t *testing.T) {
	m := newAccessScenario(t)
	m.setMember(testBob, true)
	if w := m.declare(t, testOwner); w.Code != http.StatusOK {
		t.Fatalf("declare: %d %s", w.Code, w.Body)
	}
	const method = org_tangled.CiQueryPipelinesNSID
	token := m.mint(t, testBob, method)
	if w := m.request(t, method, testRepoDid, token, nil); w.Code != http.StatusOK {
		t.Fatalf("member before removal: %d %s", w.Code, w.Body)
	}
	m.setMember(testBob, false)
	assertAccessMissing(t, m.request(t, method, testRepoDid, token, nil), m.request(t, method, accessMissingRepo, token, nil))
	if m.pdsReads != 0 || m.badReads != 0 {
		t.Fatalf("private reads: %d PDS requests, %d invalid knot tokens", m.pdsReads, m.badReads)
	}
}

type accessVault struct {
	secrets.Manager
	writes, unlocks int
}

func (v *accessVault) GetSecretsUnlocked(ctx context.Context, repo secrets.RepoIdentifier) ([]secrets.UnlockedSecret, error) {
	v.unlocks++
	return v.Manager.GetSecretsUnlocked(ctx, repo)
}

func (v *accessVault) AddSecret(ctx context.Context, s secrets.UnlockedSecret) error {
	v.writes++
	return v.Manager.AddSecret(ctx, s)
}

func (m *accessScenario) seedRun(t accessTest) {
	if err := m.pushRun(t, testRepoDid, m.owner); err != nil {
		t.Fatalf("enqueue: %v", err)
	}
}

// the knot only notifies pushes it accepted, so a public push needs no projected membership
func (m *accessScenario) pushAllowed(repo, actor syntax.DID) bool {
	// KnotNotice resolves the repo did even for public repos
	if m.plc.down.Load() || m.blockedActor(actor) {
		return false
	}
	if view, public := m.seen[repo]; public {
		return view.served
	}
	return m.member(repo, actor)
}

func (m *accessScenario) collaborator(repo, actor syntax.DID) bool {
	return m.env.knot.record(repo, org_tangled.GraphCollaboratorNSID, actor.String()) != nil
}

func (m *accessScenario) collaborators(repo syntax.DID) map[syntax.DID]bool {
	out := make(map[syntax.DID]bool)
	for _, actor := range accessPeople {
		if m.collaborator(repo, actor) {
			out[actor] = true
		}
	}
	return out
}

type knotFacts struct {
	exists, private bool
	owner           syntax.DID
	spindle         string
}

func (m *accessScenario) facts(repo syntax.DID) knotFacts {
	manifest, ok := m.env.knot.record(repo, org_tangled.RepoManifestNSID, knotclient.ManifestRkey).(org_tangled.RepoManifest)
	if !ok {
		return knotFacts{}
	}
	f := knotFacts{exists: true, private: privateManifest(manifest), owner: syntax.DID(manifest.Declaration.Owner)}
	if manifest.Spindle != nil {
		f.spindle = *manifest.Spindle
	}
	return f
}

func (m *accessScenario) blockedActor(actor syntax.DID) bool {
	return m.banned[actor]
}

type knotService uint8

const (
	notServing knotService = iota
	noKnotAnswer
	serving
)

type knotView struct {
	owner   syntax.DID
	service knotService
}

// declarer is the one spindle-side fact: who last declared the repo here
func (m *accessScenario) privateKnotView(repo syntax.DID) knotView {
	if m.unavailable() {
		return knotView{service: noKnotAnswer}
	}
	f := m.facts(repo)
	if !f.private || f.spindle != m.env.spindleDid() || repo != testRepoDid || f.owner != m.declarer {
		return knotView{}
	}
	return knotView{owner: f.owner, service: serving}
}

func (m *accessScenario) member(repo, actor syntax.DID) bool {
	view := m.privateKnotView(repo)
	return view.service == serving && actor != "" && !m.blockedActor(actor) &&
		(actor == view.owner || m.collaborator(repo, actor))
}

func (m *accessScenario) projected(repo, actor syntax.DID) bool {
	view, ok := m.seen[repo]
	return ok && view.served && (actor == view.owner || view.collabs[actor])
}

// private-era history after publish needs a live knot answer, not the projection
func (m *accessScenario) liveHistory(repo, actor syntax.DID) bool {
	view, public := m.seen[repo]
	if !public || !view.served || !m.everPrivate(repo) || m.unavailable() || m.blockedActor(actor) {
		return false
	}
	f := m.facts(repo)
	return f.exists && !f.private && f.spindle == m.env.spindleDid() && f.owner == view.owner &&
		(actor == f.owner || m.collaborator(repo, actor))
}

func (m *accessScenario) everPrivate(repo syntax.DID) bool {
	return repo == testRepoDid
}

func (m *accessScenario) enqueue(t accessTest, repo, actor syntax.DID) {
	if err := m.pushRun(t, repo, actor); (err == nil) != m.pushAllowed(repo, actor) {
		t.Fatalf("push by %s to %s: enqueued %v (%v)", actor, repo, err == nil, err)
	}
}

func (m *accessScenario) newRun(t accessTest, repo, actor syntax.DID) (models.PipelineId, workflow.PipelineSpec, *models.PipelineRecord) {
	m.sequence++
	id := models.PipelineId(fmt.Sprintf("3m%011d", m.sequence))
	sha := fmt.Sprintf("%040x", m.sequence)
	pusher, owner, did := actor.String(), m.ownerOf(repo).String(), repo.String()
	tpl := workflow.PipelineSpec{
		TriggerMetadata: &workflow.TriggerMetadata{
			Kind: "push", Actor: &pusher,
			Push: &workflow.PushTriggerData{NewSha: sha, OldSha: zeroSha, Ref: "refs/heads/main"},
			Repo: &workflow.TriggerRepo{Did: owner, RepoDid: &did, Knot: m.env.knot.host(), Repo: ptr("secret"), DefaultBranch: "main"},
		},
		Workflows: []*workflow.WorkflowSpec{{Name: "ci.yaml", Engine: "dummy", Raw: "engine: dummy", Clone: &workflow.CloneSpec{Skip: true}}},
	}
	record, err := pipelinecodec.FromTangled(id, time.Now(), tpl)
	if err != nil {
		t.Fatalf("building pipeline: %v", err)
	}
	return id, tpl, record
}

func (m *accessScenario) repoPrivate(repo syntax.DID) bool {
	return repo == testRepoDid && m.private
}

func (m *accessScenario) queued(id models.PipelineId, repo, actor, coActor syntax.DID, blocked bool) {
	private := m.repoPrivate(repo)
	if private {
		m.runs[repo].private++
	} else {
		m.runs[repo].public++
	}
	if blocked {
		m.blocked = append(m.blocked, id)
		return
	}
	m.queue = append(m.queue, queuedRun{id: id, repo: repo, actor: actor, coActor: coActor, owner: m.ownerOf(repo), private: private})
}

func (m *accessScenario) pushRun(t accessTest, repo, actor syntax.DID) error {
	id, tpl, record := m.newRun(t, repo, actor)
	if err := m.notifyPush(context.Background(), t, repo, tpl, record); err != nil {
		return err
	}
	m.queued(id, repo, actor, "", false)
	return nil
}

func (m *accessScenario) pull(t accessTest, sender, author syntax.DID) {
	if !m.private {
		return
	}
	ctx := context.Background()
	id, tpl, record := m.newRun(t, testRepoDid, sender)
	res, err := m.env.s.db.Exec(`insert into pull_events (repo_did, ticket, event, author, sender, pull, rounds, head, source_repo, source_branch, patch, pipeline_id, due)
		values (?, 'ticket', ?, ?, ?, '{}', 1, '', '', '', '', ?, 0)`, testRepoDid.String(), string(models.WebhookEventPullRequestCreated), author.String(), sender.String(), id.String())
	if err != nil {
		t.Fatalf("storing pull event: %v", err)
	}
	event, err := res.LastInsertId()
	if err != nil {
		t.Fatalf("storing pull event: %v", err)
	}
	grant, _, blocked, err := m.env.s.repoAccess().PullRun(ctx, event)
	if err == nil {
		err = m.env.s.enqueueRun(ctx, grant, tpl, record, tpl.TriggerMetadata.Repo, blocked)
	}
	runs := m.member(testRepoDid, sender) && m.member(testRepoDid, author)
	waits := m.privateKnotView(testRepoDid).service == serving && !runs && !m.blockedActor(sender) && !m.blockedActor(author)
	if (err == nil) != (runs || waits) || err == nil && blocked != waits {
		t.Fatalf("pull from %s by %s: enqueued %v blocked %v, want run %v or approval %v (%v)", sender, author, err == nil, blocked, runs, waits, err)
	}
	if err == nil {
		m.queued(id, testRepoDid, sender, author, blocked)
	}
}

func (m *accessScenario) schedule(t accessTest, claimed bool) {
	ctx := context.Background()
	id, tpl, record := m.newRun(t, testRepoDid, m.owner)
	at := m.clock.now().Add(time.Duration(m.sequence) * time.Hour).Truncate(time.Second)
	if claimed {
		if ok, err := m.env.s.db.ClaimScheduleRun(ctx, testRepoDid.String(), "ci.yaml", at, time.Minute); err != nil || !ok {
			t.Fatalf("claiming a schedule slot: %v, %v", ok, err)
		}
	}
	grant, err := m.env.s.repoAccess().ScheduleRun(ctx, testRepoDid, []string{"ci.yaml"}, at)
	if err == nil {
		err = m.env.s.enqueueRun(ctx, grant, tpl, record, tpl.TriggerMetadata.Repo, false)
	}
	if want := claimed && m.servedNow(testRepoDid); (err == nil) != want {
		t.Fatalf("scheduled run (claimed %v): enqueued %v, want %v (%v)", claimed, err == nil, want, err)
	}
	if err == nil {
		m.queued(id, testRepoDid, "", "", false)
	}
}

func (m *accessScenario) notifyPush(ctx context.Context, t accessTest, repo syntax.DID, tpl workflow.PipelineSpec, record *models.PipelineRecord) error {
	knot := serviceauth.DidWeb(m.env.knot.host())
	const method = org_tangled.EventNotifyEventNSID
	signed := m.sign(t, m.keys[knot], jwt.MapClaims{"iss": knot.String(), "aud": m.env.spindleDid(), "lxm": method}, time.Minute)
	token, err := m.verifier.VerifyToken(ctx, signed, method)
	if err != nil {
		return err
	}
	tr := tpl.TriggerMetadata
	notice, err := m.env.s.repoAccess().KnotNotice(ctx, repo, token, &org_tangled.EventPush{
		Repo: repo.String(), Actor: tr.Actor, NewSha: tr.Push.NewSha, OldSha: tr.Push.OldSha, Ref: tr.Push.Ref,
	})
	if err != nil {
		return err
	}
	grant, err := notice.Run(ctx)
	if err != nil {
		return err
	}
	return m.env.s.enqueueRun(ctx, grant, tpl, record, tr.Repo, false)
}

// strangers pile requests onto another tenant's hanging knot, which must not starve this repo
func (m *accessScenario) squeeze(t accessTest) {
	if m.slow != nil {
		close(m.slow.release)
		m.slow.done.Wait()
		m.slow = nil
		return
	}
	const method = org_tangled.SecretListSecretsNSID
	slow := &slowKnot{release: make(chan struct{})}
	m.slow = slow
	for range 40 {
		token := m.userToken(t, accessSqueezer, method)
		slow.done.Add(1)
		go func() {
			defer slow.done.Done()
			m.request(t, method, accessSlowRepo, token, nil)
		}()
	}
	last, still := int32(-1), 0
	for deadline := time.Now().Add(5 * time.Second); still < 6 && time.Now().Before(deadline); time.Sleep(50 * time.Millisecond) {
		if n := slow.arrived.Load(); n == last && n > 0 {
			still++
		} else {
			last, still = n, 0
		}
	}
}

func (m *accessScenario) approve(t accessTest, approver syntax.DID) {
	if !m.private || len(m.blocked) == 0 {
		return
	}
	const method = org_tangled.CiApprovePipelineNSID
	token := m.mint(t, approver, method)
	if token == "" {
		return
	}
	id := m.blocked[0]
	fields := map[string]any{"pipeline": id.String()}
	if !m.member(testRepoDid, approver) {
		m.deny(t, method, token, fields)
		return
	}
	if w := m.request(t, method, testRepoDid, token, fields); w.Code != http.StatusOK {
		t.Fatalf("approve by %s: %d %s", approver, w.Code, w.Body)
	}
	m.blocked = m.blocked[1:]
	m.queue = append(m.queue, queuedRun{id: id, repo: testRepoDid, actor: approver, owner: m.owner, private: m.private})
}

func (m *accessScenario) debugAllowed() bool {
	if m.private {
		return m.member(testRepoDid, testBob)
	}
	return !m.blockedActor(testBob) && m.projected(testRepoDid, testBob)
}

func (m *accessScenario) openDebug(t accessTest) {
	run := models.DebugRun{Repo: testRepoDid, Owner: m.owner, Private: m.private}
	switch {
	case m.running != nil:
		run.Owner, run.Private = m.running.run.owner, m.running.run.private
	default:
		for _, queued := range m.queue {
			if queued.repo == testRepoDid {
				run.Owner, run.Private = queued.owner, queued.private
				break
			}
		}
	}
	renew, err := m.env.s.AuthorizeRunDebugKey(context.Background(), run, m.bobKey)
	fenced := run.Private && (run.Owner != m.owner || !m.private) || m.private && !run.Private
	if want := m.debugAllowed() && !fenced; (err == nil) != want {
		t.Fatalf("debug key for a run of %s (private %v): allowed %v, want %v (%v)", run.Owner, run.Private, err == nil, want, err)
	}
	if err == nil {
		m.debugRenew, m.debugPrivate = renew, m.private
	}
}

func (m *accessScenario) renewDebug(t accessTest) {
	if m.debugRenew == nil {
		return
	}
	_, err := m.debugRenew(context.Background())
	want := m.debugAllowed()
	if err == nil && !want {
		t.Fatalf("an open debug session outlived its access")
	}
	if err != nil && want && m.debugPrivate == m.private {
		t.Fatalf("an allowed debug session lost its renewal: %v", err)
	}
	if err != nil {
		m.debugRenew = nil
	}
}

func (m *accessScenario) claim(t accessTest) {
	if len(m.queue) == 0 {
		return
	}
	ctx := context.Background()
	queued, err := m.env.s.repoAccess().NextJob(ctx, map[string]int{})
	if err != nil || queued == nil {
		t.Fatalf("next job = %+v, %v, want one of %d queued", queued, err, len(m.queue))
	}
	var pipeline models.PipelineId
	if err := m.env.s.db.QueryRow(`select pipeline_id from jobs where id = ?`, queued.ID).Scan(&pipeline); err != nil {
		t.Fatalf("reading claimed job %d: %v", queued.ID, err)
	}
	at := slices.IndexFunc(m.queue, func(q queuedRun) bool { return q.id == pipeline })
	if at < 0 {
		t.Fatalf("claimed pipeline %s, which the model never queued", pipeline)
	}
	next := m.queue[at]
	want := m.expectedRun(next)
	if want != runAllowed && next.attempts >= 7 {
		want = runRefused
	}
	unlocks := m.vault.unlocks
	grant, err := m.env.s.startClaimedRun(ctx, queued.ID)
	if (err == nil) != (want == runAllowed) {
		t.Fatalf("claim of a run on %s queued by %s: allowed %v, want outcome %d (%v)", next.repo, next.actor, err == nil, want, err)
	}
	if m.vault.unlocks != unlocks {
		t.Fatalf("claiming a job unlocked the vault")
	}
	var claimed, retry int64
	if err := m.env.s.db.QueryRow(`select claimed, auth_retry_ns from jobs where id = ?`, queued.ID).Scan(&claimed, &retry); err != nil && !errors.Is(err, sql.ErrNoRows) {
		t.Fatalf("reading job %d: %v", queued.ID, err)
	}
	deferred := claimed == 0 && retry > 0
	if deferred != (want == runDeferred) && !(want == runRefusedOrDeferred && err != nil) {
		t.Fatalf("job of %s: deferred %v, want outcome %d", next.id, deferred, want)
	}
	if deferred {
		m.queue[at].attempts++
		// bypass retry backoff without advancing m.clock
		if _, err := m.env.s.db.Exec(`update jobs set auth_retry_ns = 1 where id = ?`, queued.ID); err != nil {
			t.Fatalf("making job %d due: %v", queued.ID, err)
		}
		return
	}
	m.queue = slices.Delete(m.queue, at, at+1)
	if want == runAllowed {
		m.running = &heldRun{grant: grant, run: next}
		m.useRun(t)
	}
}

func (m *accessScenario) expectedRun(run queuedRun) runOutcome {
	if m.blockedActor(run.actor) || m.blockedActor(run.coActor) {
		return runRefused
	}
	if view, public := m.seen[run.repo]; public {
		switch {
		case run.private || view.served && run.owner != view.owner:
			return runRefused
		case !view.served && m.unavailable():
			// a repo spindle forgot sends it back to the knot, which can't answer
			return runRefusedOrDeferred
		case !view.served:
			return runRefused
		}
		return runAllowed
	}
	view := m.privateKnotView(run.repo)
	if view.service == noKnotAnswer {
		return runDeferred
	}
	if view.service == serving && run.private && run.owner == view.owner &&
		(run.actor == "" || m.member(run.repo, run.actor)) && (run.coActor == "" || m.member(run.repo, run.coActor)) {
		return runAllowed
	}
	return runRefused
}

// keep m.running after failure because RunGrant rechecks authority on every call
func (m *accessScenario) useRun(t accessTest) {
	if m.running == nil {
		return
	}
	ctx := context.Background()
	want := m.expectedRun(m.running.run) == runAllowed
	unlocks := m.vault.unlocks
	if _, err := m.running.grant.OpenSecrets(ctx, m.env.s.vault); (err == nil) != want {
		t.Fatalf("secrets for a running job: allowed %v, want %v (%v)", err == nil, want, err)
	}
	if opened := m.vault.unlocks - unlocks; opened != map[bool]int{true: 1}[want] {
		t.Fatalf("a running job unlocked the vault %d times, allowed %v", opened, want)
	}
	if _, err := m.running.grant.MintGitToken(ctx); (err == nil) != want {
		t.Fatalf("git token for a running job: allowed %v, want %v (%v)", err == nil, want, err)
	}
}

func (m *accessScenario) unavailable() bool {
	return m.down || m.plc.down.Load()
}

func (m *accessScenario) deny(t accessTest, method syntax.NSID, token string, fields map[string]any) {
	m.denyOn(t, testRepoDid, method, token, fields)
}

func copyFields(fields map[string]any) map[string]any {
	if fields == nil {
		return nil
	}
	out := make(map[string]any, len(fields))
	for k, v := range fields {
		out[k] = v
	}
	return out
}

func (m *accessScenario) denyOn(t accessTest, repo syntax.DID, method syntax.NSID, token string, fields map[string]any) {
	writes := m.vault.writes
	got := m.request(t, method, repo, token, copyFields(fields))
	assertAccessMissing(t, got, m.request(t, method, accessMissingRepo, token, copyFields(fields)))
	unhosted := m.request(t, method, accessUnhostedRepo, token, copyFields(fields))
	issuer, _ := serviceauth.ClaimedIssuer(token)
	if method == org_tangled.CiDeclareRepoNSID && issuer == testOwner && !m.down {
		if unhosted.Code != http.StatusBadRequest || !strings.Contains(unhosted.Body.String(), "OtherSpindle") {
			t.Fatalf("confirmed owner's unhosted declaration: %d %s", unhosted.Code, unhosted.Body)
		}
	} else {
		assertAccessMissing(t, got, unhosted)
	}
	if m.vault.writes != writes {
		t.Fatalf("%s: denied operation touched the vault", method)
	}
}

func (m *accessScenario) probeRead(t accessTest, token string, allowed, history bool) {
	m.probeReadOn(t, testRepoDid, token, allowed, history)
}

func (m *accessScenario) probeReadOn(t accessTest, repo syntax.DID, token string, allowed, history bool) {
	const method = org_tangled.CiQueryPipelinesNSID
	if !allowed {
		m.denyOn(t, repo, method, token, nil)
		return
	}
	w := m.request(t, method, repo, token, nil)
	if w.Code != http.StatusOK {
		t.Fatalf("read of %s: %d %s", repo, w.Code, w.Body)
	}
	var out org_tangled.CiQueryPipelines_Output
	want := m.runs[repo].public
	if history {
		want += m.runs[repo].private
	}
	if err := json.Unmarshal(w.Body.Bytes(), &out); err != nil || out.Total != want || int64(len(out.Pipelines)) != want {
		t.Fatalf("read of %s: wanted %d visible runs, got %s (%v)", repo, want, w.Body, err)
	}
}

func (m *accessScenario) probeSetting(t accessTest, token string, allowed bool) {
	answer := refusedAsMissing
	if allowed {
		answer = answered
	}
	m.probeSettingOn(t, testRepoDid, token, answer)
}

type expected uint8

const (
	refusedAsMissing expected = iota
	forbidden
	answered
)

func (m *accessScenario) probeSettingOn(t accessTest, repo syntax.DID, token string, want expected) {
	const method = org_tangled.SecretAddSecretNSID
	m.sequence++
	fields := map[string]any{"key": fmt.Sprintf("KEY_%d", m.sequence), "value": "secret value"}
	before := m.vault.writes
	switch want {
	case refusedAsMissing:
		m.denyOn(t, repo, method, token, fields)
		return
	case forbidden:
		w := m.request(t, method, repo, token, fields)
		if w.Code != http.StatusForbidden || !strings.Contains(w.Body.String(), "AccessControl") || m.vault.writes != before {
			t.Fatalf("a stranger's settings on public %s: %d %s, %d vault writes", repo, w.Code, w.Body, m.vault.writes-before)
		}
		return
	}
	w := m.request(t, method, repo, token, fields)
	if w.Code != http.StatusOK || m.vault.writes != before+1 {
		t.Fatalf("authorized settings on %s: %d %s, %d vault writes", repo, w.Code, w.Body, m.vault.writes-before)
	}
}

// settings on a public repo: the projection decides membership, a stranger learns only that the repo exists
func (m *accessScenario) publicSetting(repo, actor syntax.DID) expected {
	view := m.seen[repo]
	switch {
	case !view.served || m.blockedActor(actor):
		return refusedAsMissing
	case !m.projected(repo, actor):
		return forbidden
	case m.everPrivate(repo) && !m.liveHistory(repo, actor):
		return refusedAsMissing
	}
	return answered
}

// each repo answers this person by its own state, and one repo's minted tokens never reach the other
func (m *accessScenario) probePerson(t accessTest, actor syntax.DID) {
	const read = org_tangled.CiQueryPipelinesNSID
	const setting = org_tangled.SecretAddSecretNSID
	for _, repo := range []syntax.DID{testRepoDid, accessRepoB} {
		m.lookupRefreshes(repo)
		view, public := m.seen[repo]
		if !public {
			m.probeReadOn(t, repo, m.userToken(t, actor, read), false, false)
			if token := m.mintAt(t, repo, actor, read, time.Minute); token != "" {
				m.probeReadOn(t, repo, token, m.member(repo, actor), true)
			}
			continue
		}
		m.probeReadOn(t, repo, m.userToken(t, actor, read), view.served && !m.blockedActor(actor), false)
		if token := m.mintAt(t, repo, actor, read, time.Minute); token != "" {
			m.probeReadOn(t, repo, token, view.served && !m.blockedActor(actor), m.liveHistory(repo, actor))
		}
		m.probeSettingOn(t, repo, m.userToken(t, actor, setting), m.publicSetting(repo, actor))
	}
	for _, pair := range [][2]syntax.DID{{testRepoDid, accessRepoB}, {accessRepoB, testRepoDid}} {
		for _, method := range []syntax.NSID{read, setting} {
			token := m.mintAt(t, pair[0], actor, method, time.Minute)
			if token == "" {
				continue
			}
			var fields map[string]any
			if method == setting {
				fields = map[string]any{"key": "CROSS", "value": "v"}
			}
			writes := m.vault.writes
			assertAccessMissing(t, m.request(t, method, pair[1], token, copyFields(fields)), m.request(t, method, accessMissingRepo, token, copyFields(fields)))
			if m.vault.writes != writes {
				t.Fatalf("a token minted for %s wrote %s's vault", pair[0], pair[1])
			}
		}
	}
}

func (m *accessScenario) publish(t accessTest) {
	m.private = false
	m.writeManifest()
	m.env.knot.declare(m.owner, "secret", testRepoDid)
	m.backfill(t, testRepoDid)
	m.seedRun(t)
}

func TestLivePrivateRepoAuthorityModel(t *testing.T) {
	pbt.Check(t, 100, func(r *rapid.T) {
		m := newAccessScenario(t)
		r.Cleanup(func() {
			if m.slow != nil {
				m.squeeze(r)
			}
			m.env.knot.srv.Close()
			_ = m.env.s.db.Close()
		})
		const read = org_tangled.CiQueryPipelinesNSID
		const setting = org_tangled.SecretAddSecretNSID
		if w := m.declare(r, m.owner); w.Code != http.StatusOK {
			r.Fatalf("initial declare: %d %s", w.Code, w.Body)
		}
		m.declarer = m.owner
		m.setMember(testBob, true)
		m.setMember(testCarol, true)
		m.enqueue(r, testRepoDid, testBob)
		m.seedRun(r)
		m.enqueue(r, accessRepoB, testBob)
		heldRead, heldSetting := m.mint(r, testBob, read), m.mint(r, testBob, setting)
		people := rapid.SampledFrom(accessPeople)
		steps := rapid.IntRange(8, 20).Draw(r, "steps")
		for range steps {
			action := rapid.SampledFrom([]string{"declare", "member", "transfer", "ban", "outage", "switch", "clear", "delete", "publish", "reclaim", "mint", "advance", "read", "settings", "ssh", "claim", "seed", "secrets", "approve", "plc", "squeeze", "pull", "schedule", "deliver", "deliver", "drop", "refresh"}).Draw(r, "action")
			switch action {
			case "declare":
				if !m.private {
					break
				}
				actor := people.Draw(r, "declarer")
				if !m.unavailable() && !m.deleted && m.spindle == m.env.spindleDid() && actor == m.owner && !m.blockedActor(actor) {
					if w := m.declare(r, actor); w.Code != http.StatusOK {
						r.Fatalf("declare: %d %s", w.Code, w.Body)
					}
					m.declarer = actor
				} else {
					m.deny(r, org_tangled.CiDeclareRepoNSID, m.userToken(r, actor, org_tangled.CiDeclareRepoNSID), map[string]any{})
				}
			case "member":
				repo := rapid.SampledFrom([]syntax.DID{testRepoDid, accessRepoB}).Draw(r, "repo of collaborator")
				who := rapid.SampledFrom([]syntax.DID{testBob, testCarol, testDave}).Draw(r, "collaborator")
				switch _, public := m.seen[repo]; {
				case !m.facts(repo).exists:
				case public:
					m.setPublicMember(repo, who, !m.collaborator(repo, who))
					m.probePublicMembers(r)
				default:
					m.setMember(who, !m.collaborator(testRepoDid, who))
				}
			case "deliver", "drop":
				if len(m.feed) == 0 {
					break
				}
				i := rapid.IntRange(0, len(m.feed)-1).Draw(r, "event")
				if action == "drop" {
					m.feed = slices.Delete(m.feed, i, i+1)
				} else {
					m.deliver(r, i)
				}
			case "refresh":
				repo := rapid.SampledFrom([]syntax.DID{testRepoDid, accessRepoB}).Draw(r, "refreshed")
				if _, public := m.seen[repo]; public {
					m.refresh(r, repo)
				}
			case "transfer":
				repo := rapid.SampledFrom([]syntax.DID{testRepoDid, accessRepoB}).Draw(r, "transferred")
				switch _, public := m.seen[repo]; {
				case !m.facts(repo).exists:
				case public:
					m.setPublicManifest(repo, testNewOwner, m.facts(repo).spindle)
				default:
					m.owner = testNewOwner
					m.writeManifest()
				}
			case "ban":
				who := rapid.SampledFrom([]syntax.DID{testBob, testCarol}).Draw(r, "banned")
				method := syntax.NSID(org_tangled.TempSpindleModerationBanNSID)
				if m.banned[who] {
					method = org_tangled.TempSpindleModerationUnbanNSID
				}
				w := m.request(r, method, testRepoDid, m.userToken(r, accessAdmin, method), map[string]any{"did": who.String()})
				if w.Code != http.StatusOK {
					r.Fatalf("moderation: %d %s", w.Code, w.Body)
				}
				m.banned[who] = !m.banned[who]
			case "advance":
				m.clock.advance(rapid.SampledFrom([]time.Duration{time.Second, 11 * time.Second, 61 * time.Second}).Draw(r, "by"))
			case "plc":
				m.plc.down.Store(!m.plc.down.Load())
			case "squeeze":
				m.squeeze(r)
			case "outage":
				m.down = !m.down
			case "switch", "clear", "reclaim":
				repo := rapid.SampledFrom([]syntax.DID{testRepoDid, accessRepoB}).Draw(r, "repo of spindle")
				m.setSpindle(repo, map[string]string{"switch": "did:web:other-spindle.example", "reclaim": m.env.spindleDid()}[action])
			case "delete":
				m.deleteRepo(rapid.SampledFrom([]syntax.DID{testRepoDid, accessRepoB}).Draw(r, "deleted"))
			case "publish":
				if m.private && m.privateKnotView(testRepoDid).service == serving {
					m.publish(r)
				}
			case "mint":
				if token := m.mint(r, testBob, read); token != "" {
					heldRead = token
				}
				if token := m.mint(r, testBob, setting); token != "" {
					heldSetting = token
				}
			case "read":
				if m.private {
					actor := people.Draw(r, "reader")
					m.probeRead(r, m.userToken(r, actor, read), false, false)
					m.probeRead(r, m.mint(r, actor, read), m.member(testRepoDid, actor), true)
				} else {
					m.lookupRefreshes(testRepoDid)
					if !m.live(heldRead) {
						heldRead = m.mint(r, testBob, read)
					}
					m.probeRead(r, heldRead, m.seen[testRepoDid].served && (heldRead == "" || !m.blockedActor(testBob)), heldRead != "" && m.liveHistory(testRepoDid, testBob))
				}
			case "settings":
				if m.private {
					m.probeSetting(r, heldSetting, m.member(testRepoDid, testBob) && m.live(heldSetting))
				}
			case "ssh":
				m.openDebug(r)
			case "claim":
				m.claim(r)
			case "secrets":
				m.useRun(r)
			case "seed":
				repo := rapid.SampledFrom([]syntax.DID{testRepoDid, accessRepoB}).Draw(r, "pushed repo")
				m.enqueue(r, repo, rapid.SampledFrom([]syntax.DID{m.ownerOf(repo), testBob, testCarol}).Draw(r, "pusher"))
			case "pull":
				people := []syntax.DID{m.owner, testBob, testCarol, testNewOwner}
				m.pull(r, rapid.SampledFrom(people).Draw(r, "sender"), rapid.SampledFrom(people).Draw(r, "author"))
			case "schedule":
				m.schedule(r, rapid.Bool().Draw(r, "claimed"))
			case "approve":
				m.approve(r, rapid.SampledFrom([]syntax.DID{m.owner, testBob, testCarol}).Draw(r, "approver"))
			}
			m.renewDebug(r)
			m.lookupRefreshes(testRepoDid)
			m.lookupRefreshes(accessRepoB)
			m.probePerson(r, people.Draw(r, "probed"))
			if m.private {
				m.probeRead(r, heldRead, m.member(testRepoDid, testBob) && m.live(heldRead), true)
				m.probeSetting(r, m.userToken(r, m.owner, setting), m.privateKnotView(testRepoDid).service == serving && !m.blockedActor(m.owner))
				if len(m.env.knot.recordsOf(testRepoDid)) != 0 || m.pdsReads != 0 {
					r.Fatalf("private repo entered firehose or PDS: %d PDS reads", m.pdsReads)
				}
			} else {
				m.probeRead(r, "", m.seen[testRepoDid].served, false)
			}
			if m.badReads != 0 || m.pdsLeaks != 0 {
				r.Fatalf("knot saw %d invalid tokens, a pds saw %d repo tokens or repo dids", m.badReads, m.pdsLeaks)
			}
		}
	})
}

func TestOpenPrivateLogStreamEndsWithMembership(t *testing.T) {
	m := newAccessScenario(t)
	m.env.s.access = repoaccess.NewLive(m.env.s.db, m.env.s.knots, &m.env.s.cfg.Server, m.env.s, nil)
	m.router = m.env.s.XrpcRouter()
	m.setMember(testBob, true)
	if w := m.declare(t, testOwner); w.Code != http.StatusOK {
		t.Fatalf("declare: %d %s", w.Code, w.Body)
	}
	m.seedRun(t)
	wid := models.WorkflowId{PipelineId: models.PipelineId(fmt.Sprintf("3m%011d", m.sequence)), Name: "ci.yaml"}
	logDir := m.env.s.cfg.Server.LogDir
	if err := os.MkdirAll(logDir, 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(models.LogFilePath(logDir, wid), nil, 0o644); err != nil {
		t.Fatal(err)
	}
	server := httptest.NewServer(m.router)
	defer server.Close()

	const method = syntax.NSID(org_tangled.CiSubscribePipelineLogsNSID)
	follow := func(actor syntax.DID) <-chan time.Time {
		query := url.Values{"repo": {testRepoDid.String()}, "pipeline": {wid.PipelineId.String()}}
		header := http.Header{"Authorization": {"Bearer " + m.mintFor(t, actor, method, 3*time.Second)}}
		conn, _, err := websocket.DefaultDialer.Dial("ws"+strings.TrimPrefix(server.URL, "http")+"/"+method.String()+"?"+query.Encode(), header)
		if err != nil {
			t.Fatalf("%s follows the logs: %v", actor, err)
		}
		t.Cleanup(func() { conn.Close() })
		closed := make(chan time.Time, 1)
		go func() {
			for {
				if _, _, err := conn.ReadMessage(); err != nil {
					closed <- time.Now()
					return
				}
			}
		}()
		return closed
	}
	owner, member := follow(testOwner), follow(testBob)

	select {
	case <-owner:
		t.Fatal("owner's stream closed at bearer expiry")
	case <-member:
		t.Fatal("member's stream closed at bearer expiry")
	case <-time.After(4 * time.Second):
	}
	m.setMember(testBob, false)
	select {
	case <-member:
	case <-time.After(authoritylease.Lifetime + 5*time.Second):
		t.Fatal("a removed member's log stream stayed open")
	}
	select {
	case <-owner:
		t.Fatal("the owner's log stream closed with the member's")
	case <-time.After(time.Second):
	}
}

func TestRepoReadGrantIsBoundAndExpires(t *testing.T) {
	m := newAccessScenario(t)
	if w := m.declare(t, m.owner); w.Code != http.StatusOK {
		t.Fatalf("declare: %d %s", w.Code, w.Body)
	}
	m.seedRun(t)
	const method = org_tangled.CiQueryPipelinesNSID
	sa := serviceauth.NewServiceAuth(m.env.s.l, m.env.s.res.Directory(), m.env.spindleDid())
	tok, err := sa.VerifyHeldToken(t.Context(), m.mint(t, m.owner, method), method)
	if err != nil {
		t.Fatal(err)
	}
	a := m.env.s.repoAccess()
	g, err := a.Read(t.Context(), testRepoDid, repoaccess.VerifiedPrincipal(tok), method)
	if err != nil {
		t.Fatal(err)
	}
	query := func(a *repoaccess.Access, g repoaccess.ReadGrant) (int64, error) {
		_, _, total, err := a.QueryPipelines(t.Context(), g, nil, "", nil, 50)
		return total, err
	}
	if total, err := query(a, g); err != nil || total != 1 {
		t.Fatalf("live grant returned %d runs, %v", total, err)
	}
	if _, err := a.Pipeline(t.Context(), g, "3lzzzzzzzzzzz"); !errors.Is(err, repoaccess.ErrRefused) {
		t.Fatalf("query grant reached getPipeline: %v", err)
	}
	if _, err := query(a, repoaccess.ReadGrant{}); !errors.Is(err, repoaccess.ErrRefused) {
		t.Fatalf("zero grant reached store: %v", err)
	}
	if _, err := query(a.WithOperations(repoaccess.Operations{}), g); !errors.Is(err, repoaccess.ErrRefused) {
		t.Fatalf("another access instance consumed grant: %v", err)
	}
	m.clock.advance(11 * time.Second)
	if _, err := query(a, g); !errors.Is(err, repoaccess.ErrRefused) {
		t.Fatalf("expired grant reached store: %v", err)
	}
	m.spindle = "did:web:other-spindle.example"
	m.writeManifest()
	if _, err := g.Renew(t.Context()); !errors.Is(err, repoaccess.ErrRefused) {
		t.Fatalf("expired grant renewed after switch: %v", err)
	}
}
