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
	"maps"
	"net/http"
	"net/http/httptest"
	"net/url"
	"os"
	"path/filepath"
	"reflect"
	"slices"
	"strconv"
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
	"tangled.org/core/jetstream"
	"tangled.org/core/notifier"
	"tangled.org/core/pbt"
	"tangled.org/core/spindle/db"
	"tangled.org/core/spindle/internal/authoritylease"
	"tangled.org/core/spindle/internal/repoaccess"
	"tangled.org/core/spindle/knotclient"
	"tangled.org/core/spindle/models"
	pipelinecodec "tangled.org/core/spindle/pipeline"
	"tangled.org/core/spindle/secrets"
	"tangled.org/core/spindle/webhook"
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

// the admin runs the spindle but has no repo role. every repo treats it as a stranger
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
	hooks        *hookWorld
	cron         *pipelineScheduler
	cronAt       time.Time
	cronT        accessTest
	cronRuns     []cronResult
	newKnots     func() *knotclient.Client
	privateEra   []models.PipelineId
	sequence     int
	clock        *modelClock
	plc          *plcOutage
	expiry       map[string]time.Time
	pdsLeaks     int
	bobKey       gossh.PublicKey
	debugRenew   func(context.Context) (time.Time, error)
	debugUntil   time.Time
	debugPrivate bool
	queue        []queuedRun
	running      *heldRun
	blocked      []queuedRun
	slow         *slowKnot
	verifier     *serviceauth.ServiceAuth
	// a test can hold a knot request here, before it gets answered
	knotHook func(*http.Request)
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

// what spindle knows about a public repo, as of its last firehose event or refresh
type publicView struct {
	served  bool
	owner   syntax.DID
	collabs map[syntax.DID]bool
}

type queuedRun struct {
	id      models.PipelineId
	repo    syntax.DID
	actor   syntax.DID
	coActor syntax.DID
	owner   syntax.DID
	private bool
	// pulls and approvals get their people checked again when claimed, pushes don't
	member   bool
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
	m.newKnots = func() *knotclient.Client { return knotclient.New(m.plc, client, true).SignedBy(signer) }
	e.s.knots = m.newKnots()
	e.s.access = repoaccess.NewLive(e.s.db, e.s.knots, &e.s.cfg.Server, e.s, m.clock.now)
	m.hooks = newHookWorld(t, m)
	e.s.cfg.Server.Dev = true
	m.router = e.s.XrpcRouter()
	m.writeManifest()
	m.serveB(t)
	return m
}

// the second repo starts out public, and spindle gets it through the firehose backfill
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

// only public repos go on the firehose, and spindle may apply those late, out of order, or never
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

// each applied event makes spindle re-read the knot, and its view is only as fresh as the last event or refresh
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

// a dropped event gets fixed later, by the retry loop or by a lookup like this one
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

// every person on every public repo, checked against what spindle last applied
func (m *accessScenario) probePublicMembers(t accessTest) {
	const setting = org_tangled.SecretAddSecretNSID
	for _, repo := range []syntax.DID{testRepoDid, accessRepoB} {
		if _, public := m.seen[repo]; !public {
			continue
		}
		for _, actor := range accessPeople {
			m.probeSettingOn(t, repo, m.userToken(t, actor, setting), m.publicPrivileged(repo, actor))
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

// a public transfer here stands in for a foster or migration, because the knot refuses owner changes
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

// an unserved public repo gets asked about on request, and kept only if its manifest points to this spindle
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
		// once spindle sees the repo gone, its queued runs and hooks go with it
		m.queue = slices.DeleteFunc(m.queue, func(q queuedRun) bool { return q.repo == repo })
		m.hooks.mu.Lock()
		maps.DeleteFunc(m.hooks.hooks, func(_ int64, h *modelHook) bool { return h.repo == repo })
		m.hooks.mu.Unlock()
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
	if m.knotHook != nil {
		m.knotHook(r)
	}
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

// a private repo's token goes only to its owner and collaborators, and only to the spindle its manifest points to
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

// the knot only sends notices for pushes it accepted, and a public push needs no membership check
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

// the only spindle side fact kept for a private repo is who declared it here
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

// private-era history after publish is judged by the same live knot answer as a privileged op
func (m *accessScenario) liveHistory(repo, actor syntax.DID) bool {
	_, public := m.seen[repo]
	return public && m.everPrivate(repo) && m.publicPrivileged(repo, actor) == answered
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

func (m *accessScenario) queued(run queuedRun, blocked bool) {
	run.owner, run.private = m.ownerOf(run.repo), m.repoPrivate(run.repo)
	if run.private {
		m.privateEra = append(m.privateEra, run.id)
		m.runs[run.repo].private++
	} else {
		m.runs[run.repo].public++
	}
	if blocked {
		m.blocked = append(m.blocked, queuedRun{id: run.id, repo: run.repo, private: run.private})
		return
	}
	m.queue = append(m.queue, run)
}

func (m *accessScenario) pushRun(t accessTest, repo, actor syntax.DID) error {
	id, tpl, record := m.newRun(t, repo, actor)
	if err := m.notifyPush(context.Background(), t, repo, tpl, record); err != nil {
		return err
	}
	m.queued(queuedRun{id: id, repo: repo, actor: actor}, false)
	return nil
}

func (m *accessScenario) pull(t accessTest, repo, sender, author syntax.DID) {
	ctx := context.Background()
	id, tpl, record := m.newRun(t, repo, sender)
	res, err := m.env.s.db.Exec(`insert into pull_events (repo_did, ticket, event, author, sender, pull, rounds, head, source_repo, source_branch, patch, pipeline_id, due)
		values (?, 'ticket', ?, ?, ?, '{}', 1, '', '', '', '', ?, 0)`, repo.String(), string(models.WebhookEventPullRequestCreated), author.String(), sender.String(), id.String())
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
	runs, waits := m.pullOutcome(repo, sender, author)
	if (err == nil) != (runs || waits) || err == nil && blocked != waits {
		t.Fatalf("pull on %s from %s by %s: enqueued %v blocked %v, want run %v or approval %v (%v)", repo, sender, author, err == nil, blocked, runs, waits, err)
	}
	if err == nil {
		m.queued(queuedRun{id: id, repo: repo, actor: sender, coActor: author, member: true}, blocked)
	}
}

// the reads fire together on one knot, and a read queued behind another slot would look like a wrong answer
func (m *accessScenario) crowd(t *rapid.T) {
	type ask struct {
		repo, actor syntax.DID
		token       string
		want        expected
		got         *httptest.ResponseRecorder
	}
	const method = org_tangled.SecretListSecretsNSID
	repo := rapid.SampledFrom([]syntax.DID{testRepoDid, accessRepoB}).Draw(t, "crowded repo")
	// spindle drops the repo and never hears it come back, leaving every request to ask the knot
	if view, public := m.seen[repo]; public && view.served && m.facts(repo).exists && !m.unavailable() && rapid.Bool().Draw(t, "missed the way back") {
		owner := m.facts(repo).owner
		m.setPublicManifest(repo, owner, "did:web:other-spindle.example")
		m.deliver(t, len(m.feed)-1)
		m.setPublicManifest(repo, owner, m.env.spindleDid())
		m.feed = m.feed[:len(m.feed)-1]
	}
	people := append([]syntax.DID{testBob}, accessPeople...)
	if owner := m.ownerOf(repo); owner != "" {
		people = append(people, owner, owner)
	}
	asks := make([]ask, rapid.IntRange(4, 8).Draw(t, "crowd"))
	for i := range asks {
		actor := rapid.SampledFrom(people).Draw(t, "in the crowd")
		asks[i] = ask{repo: repo, actor: actor, token: m.userToken(t, actor, method), want: m.settingsAnswer(repo, actor)}
	}
	var wg sync.WaitGroup
	for i := range asks {
		wg.Go(func() { asks[i].got = m.request(t, method, asks[i].repo, asks[i].token, nil) })
	}
	wg.Wait()
	for _, a := range asks {
		switch a.want {
		case refusedAsMissing:
			assertAccessMissing(t, a.got, m.request(t, method, accessMissingRepo, a.token, nil))
		case forbidden:
			if a.got.Code != http.StatusForbidden || !strings.Contains(a.got.Body.String(), "AccessControl") {
				t.Fatalf("crowded settings of %s on %s: %d %s, want forbidden", a.actor, a.repo, a.got.Code, a.got.Body)
			}
		case unavailable:
			if !retryable(a.got) {
				t.Fatalf("crowded settings of %s on %s: %d %s, want a retry", a.actor, a.repo, a.got.Code, a.got.Body)
			}
		case answered:
			if a.got.Code != http.StatusOK {
				t.Fatalf("crowded settings of %s on %s: %d %s", a.actor, a.repo, a.got.Code, a.got.Body)
			}
		}
	}
}

// a private pull runs when both people are members, otherwise it waits for approval while spindle serves the repo
// on a public repo, a knot that can't vouch for one of them gets retried instead
func (m *accessScenario) pullOutcome(repo, sender, author syntax.DID) (runs, waits bool) {
	if m.blockedActor(sender) || m.blockedActor(author) {
		return false, false
	}
	if view, public := m.seen[repo]; public {
		if !view.served {
			return false, false
		}
		for _, actor := range []syntax.DID{sender, author} {
			switch m.publicPrivileged(repo, actor) {
			case answered:
			case unavailable:
				return false, false
			default:
				return false, true
			}
		}
		return true, false
	}
	runs = m.member(repo, sender) && m.member(repo, author)
	return runs, m.privateKnotView(repo).service == serving && !runs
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
		m.queued(queuedRun{id: id, repo: testRepoDid}, false)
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
	if len(m.blocked) == 0 {
		return
	}
	run := m.blocked[0]
	// skip runs that waited through a publish, the model doesn't cover those
	if run.private != m.repoPrivate(run.repo) {
		return
	}
	const method = org_tangled.CiApprovePipelineNSID
	fields := map[string]any{"pipeline": run.id.String()}
	if run.private {
		token := m.mintAt(t, run.repo, approver, method, time.Minute)
		if token == "" {
			return
		}
		if !m.member(run.repo, approver) {
			m.denyOn(t, run.repo, method, token, fields)
			return
		}
		if w := m.request(t, method, run.repo, token, fields); w.Code != http.StatusOK {
			t.Fatalf("approve by %s: %d %s", approver, w.Code, w.Body)
		}
	} else {
		w, ok := m.hookRequest(t, run.repo, approver, method, fields)
		if !ok {
			return
		}
		if w.Code != http.StatusOK {
			t.Fatalf("approve on public %s by %s: %d %s", run.repo, approver, w.Code, w.Body)
		}
	}
	m.blocked = m.blocked[1:]
	run.actor, run.owner, run.member = approver, m.ownerOf(run.repo), true
	m.queue = append(m.queue, run)
}

func (m *accessScenario) debugAllowed() bool {
	if m.private {
		return m.member(testRepoDid, testBob)
	}
	return m.publicPrivileged(testRepoDid, testBob) == answered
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
		m.debugRenew, m.debugUntil, m.debugPrivate = renew, m.clock.now().Add(authoritylease.Lifetime), m.private
	}
}

func (m *accessScenario) renewDebug(t accessTest) {
	if m.debugRenew == nil {
		return
	}
	until, err := m.debugRenew(context.Background())
	want := m.debugAllowed()
	if err == nil && !want {
		t.Fatalf("an open debug session outlived its access")
	}
	if err != nil && want && m.debugPrivate == m.private {
		t.Fatalf("an allowed debug session lost its renewal: %v", err)
	}
	switch {
	case err == nil:
		m.debugUntil = until
	// the watcher keeps retrying a renewal the knot couldn't answer, until the lease runs out
	case errors.Is(err, authoritylease.ErrUnavailable) && m.clock.now().Before(m.debugUntil):
	default:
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
			// with the knot down and spindle having forgotten the repo, the run is refused or deferred
			return runRefusedOrDeferred
		case !view.served:
			return runRefused
		}
		for _, actor := range []syntax.DID{run.actor, run.coActor} {
			if actor == "" || !run.member {
				continue
			}
			switch m.publicPrivileged(run.repo, actor) {
			case answered:
			case unavailable:
				return runDeferred
			default:
				return runRefused
			}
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
	unavailable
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
	case unavailable:
		w := m.request(t, method, repo, token, fields)
		if !retryable(w) || m.vault.writes != before {
			t.Fatalf("settings on public %s the knot can't vouch for: %d %s, %d vault writes", repo, w.Code, w.Body, m.vault.writes-before)
		}
		return
	}
	w := m.request(t, method, repo, token, fields)
	if w.Code != http.StatusOK || m.vault.writes != before+1 {
		t.Fatalf("authorized settings on %s: %d %s, %d vault writes", repo, w.Code, w.Body, m.vault.writes-before)
	}
}

// strangers get the same answer as a missing repo
// everyone else needs the manifest to point to this spindle and the owner, and to be that owner or a collaborator
// a knot that can't say, or an owner the projection hasn't caught up with, gets retried
func (m *accessScenario) publicPrivileged(repo, actor syntax.DID) expected {
	view, f := m.seen[repo], m.facts(repo)
	switch {
	case !view.served || m.blockedActor(actor):
		return refusedAsMissing
	case !m.projected(repo, actor):
		return forbidden
	case m.unavailable():
		return unavailable
	case !f.exists, f.private, f.spindle != m.env.spindleDid():
		return refusedAsMissing
	case f.owner != view.owner:
		return unavailable
	case actor == f.owner:
		return answered
	case !m.collaborator(repo, actor):
		return forbidden
	}
	return answered
}

// each repo answers by its own state, and a token minted for one repo never works on the other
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
		m.probeSettingOn(t, repo, m.userToken(t, actor, setting), m.publicPrivileged(repo, actor))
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
	m.probeProvenance(t, actor)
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
			m.hooks.release()
			m.hooks.srv.Close()
			m.env.knot.srv.Close()
			_ = m.env.s.db.Close()
		})
		const read = org_tangled.CiQueryPipelinesNSID
		const setting = org_tangled.SecretAddSecretNSID
		if w := m.declare(r, m.owner); w.Code != http.StatusOK {
			r.Fatalf("initial declare: %d %s", w.Code, w.Body)
		}
		m.declarer = m.owner
		m.newCron()
		m.setMember(testBob, true)
		m.setMember(testCarol, true)
		m.enqueue(r, testRepoDid, testBob)
		m.seedRun(r)
		m.enqueue(r, accessRepoB, testBob)
		heldRead, heldSetting := m.mint(r, testBob, read), m.mint(r, testBob, setting)
		people := rapid.SampledFrom(accessPeople)
		steps := rapid.IntRange(8, 20).Draw(r, "steps")
		for range steps {
			action := rapid.SampledFrom([]string{"declare", "member", "transfer", "ban", "outage", "switch", "clear", "delete", "publish", "reclaim", "mint", "advance", "read", "settings", "ssh", "claim", "seed", "secrets", "approve", "plc", "squeeze", "pull", "schedule", "deliver", "deliver", "drop", "refresh", "hook", "hook", "hookpush", "hookpush", "crossing", "release", "redeliver", "deliveries", "tick", "tick", "restart", "crowd"}).Draw(r, "action")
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
			case "tick":
				m.tick(r)
			case "restart":
				m.restart(r, rapid.Bool().Draw(r, "crash mid-claim"))
			case "hook":
				m.editHook(r, rapid.SampledFrom([]syntax.DID{testRepoDid, accessRepoB}).Draw(r, "hook repo"), false)
			case "hookpush":
				m.hookPush(r, false)
			case "crossing":
				m.crossing(r)
			case "release":
				m.releaseHook(r)
			case "redeliver":
				m.redeliver(r)
			case "deliveries":
				m.listDeliveries(r)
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
				repo := rapid.SampledFrom([]syntax.DID{testRepoDid, accessRepoB}).Draw(r, "pulled repo")
				people := []syntax.DID{testBob, testCarol, testNewOwner}
				if owner := m.ownerOf(repo); owner != "" {
					people = append(people, owner)
				}
				m.pull(r, repo, rapid.SampledFrom(people).Draw(r, "sender"), rapid.SampledFrom(people).Draw(r, "author"))
			case "schedule":
				m.schedule(r, rapid.Bool().Draw(r, "claimed"))
			case "crowd":
				m.crowd(r)
			case "approve":
				m.approve(r, rapid.SampledFrom([]syntax.DID{m.owner, m.ownerB, testBob, testCarol}).Draw(r, "approver"))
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
			m.hooks.check(r)
			if m.badReads != 0 || m.pdsLeaks != 0 {
				r.Fatalf("knot saw %d invalid tokens, a pds saw %d repo tokens or repo dids", m.badReads, m.pdsLeaks)
			}
		}
	})
}

func TestDroppedRemovalStillEndsPublicCollaboratorPrivileges(t *testing.T) {
	m := newAccessScenario(t)
	const setting = org_tangled.SecretAddSecretNSID
	run := models.DebugRun{Repo: accessRepoB, Owner: m.ownerB}
	m.probeSettingOn(t, accessRepoB, m.userToken(t, testBob, setting), answered)
	renew, err := m.env.s.AuthorizeRunDebugKey(context.Background(), run, m.bobKey)
	if err != nil {
		t.Fatalf("debug key before the removal: %v", err)
	}
	m.setPublicMember(accessRepoB, testBob, false)
	m.feed = nil
	if !m.projected(accessRepoB, testBob) {
		t.Fatal("the dropped removal reached spindle")
	}
	m.probeSettingOn(t, accessRepoB, m.userToken(t, testBob, setting), forbidden)
	if _, err := renew(context.Background()); err == nil {
		t.Fatal("an open debug session outlived the removal")
	}
	if _, err := m.env.s.AuthorizeRunDebugKey(context.Background(), run, m.bobKey); err == nil {
		t.Fatal("a removed collaborator opened debug ssh")
	}
}

func TestDroppedSwitchAwayEndsPublicPrivileges(t *testing.T) {
	m := newAccessScenario(t)
	const setting = org_tangled.SecretAddSecretNSID
	m.setSpindle(accessRepoB, "did:web:other-spindle.example")
	m.feed = nil
	if !m.seen[accessRepoB].served {
		t.Fatal("the dropped switch reached spindle")
	}
	for _, actor := range []syntax.DID{m.ownerB, testBob} {
		m.probeSettingOn(t, accessRepoB, m.userToken(t, actor, setting), refusedAsMissing)
	}
}

// a knot blip makes the renewal retryable, and it works again once the knot is back
func TestPublicDebugRenewalIsRetryableThroughAKnotBlip(t *testing.T) {
	m := newAccessScenario(t)
	renew, err := m.env.s.AuthorizeRunDebugKey(context.Background(), models.DebugRun{Repo: accessRepoB, Owner: m.ownerB}, m.bobKey)
	if err != nil {
		t.Fatalf("debug key: %v", err)
	}
	m.down = true
	if _, err := renew(context.Background()); !errors.Is(err, authoritylease.ErrUnavailable) {
		t.Fatalf("renewal while the knot is down: %v, want a retryable error", err)
	}
	m.down = false
	if _, err := renew(context.Background()); err != nil {
		t.Fatalf("renewal once the knot is back: %v", err)
	}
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
	logPath := models.LogFilePath(m.env.s.cfg.Server.LogDir, testRepoDid.String(), wid)
	if err := os.MkdirAll(filepath.Dir(logPath), 0o700); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(logPath, nil, 0o600); err != nil {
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

type modelHook struct {
	repo   syntax.DID
	path   string
	active bool
	push   bool
}

// the receiver checks each arrival right away, against the state the delivery was sent under
type hookWorld struct {
	m          *accessScenario
	srv        *httptest.Server
	mu         sync.Mutex
	hooks      map[int64]*modelHook
	arrivals   map[int64]int
	privateEra map[string]bool
	wrong      []string
	arrived    chan struct{}
	failNext   bool
	holdNext   bool
	held       *heldDelivery
	paths      int
}

// keeps the owner and visibility from when it fired, and a retry can see if either changed
type heldDelivery struct {
	hook    int64
	path    string
	owner   syntax.DID
	private bool
	release chan struct{}
	wh      *webhook.Service
}

func newHookWorld(t *testing.T, m *accessScenario) *hookWorld {
	h := &hookWorld{m: m, hooks: make(map[int64]*modelHook), arrivals: make(map[int64]int), privateEra: make(map[string]bool), arrived: make(chan struct{}, 1024)}
	h.srv = httptest.NewServer(http.HandlerFunc(h.receive))
	t.Cleanup(func() {
		h.release()
		h.srv.Close()
	})
	return h
}

func (h *hookWorld) receive(w http.ResponseWriter, r *http.Request) {
	id, _ := strconv.ParseInt(r.Header.Get("X-Tangled-Hook-ID"), 10, 64)
	event := r.Header.Get("X-Tangled-Event")
	h.mu.Lock()
	hook := h.hooks[id]
	switch {
	case hook == nil:
		h.wrong = append(h.wrong, fmt.Sprintf("hook %d got %s after it was deleted", id, event))
	case !hook.active:
		h.wrong = append(h.wrong, fmt.Sprintf("disabled hook %d got %s", id, event))
	case hook.path != r.URL.Path:
		h.wrong = append(h.wrong, fmt.Sprintf("hook %d got %s at %s, its url is %s", id, event, r.URL.Path, hook.path))
	case event == string(models.WebhookEventPush) && !hook.push:
		h.wrong = append(h.wrong, fmt.Sprintf("hook %d got a push it unsubscribed from", id))
	case !h.m.servedNow(hook.repo):
		h.wrong = append(h.wrong, fmt.Sprintf("hook %d got %s for %s, which spindle doesn't serve", id, event, hook.repo))
	}
	h.arrivals[id]++
	delivery := r.Header.Get("X-Tangled-Delivery")
	body, _ := io.ReadAll(r.Body)
	if _, seen := h.privateEra[delivery]; !seen {
		h.privateEra[delivery] = bytes.Contains(body, []byte("refs/heads/private-"))
	}
	var hold chan struct{}
	if h.holdNext {
		h.holdNext = false
		hold = make(chan struct{})
		h.held = &heldDelivery{hook: id, path: r.URL.Path, release: hold}
	}
	fail := h.failNext
	h.failNext = false
	h.mu.Unlock()
	h.arrived <- struct{}{}
	if hold != nil {
		<-hold
		fail = true
	}
	if fail {
		w.WriteHeader(http.StatusServiceUnavailable)
	}
}

// for a public repo the projection says who owns it, for a private one the live knot does
func (m *accessScenario) ownerNow(repo syntax.DID) syntax.DID {
	if view, public := m.seen[repo]; public {
		return view.owner
	}
	return m.privateKnotView(repo).owner
}

func (h *hookWorld) check(t accessTest) {
	h.mu.Lock()
	defer h.mu.Unlock()
	if len(h.wrong) > 0 {
		t.Fatalf("webhook deliveries broke the model: %v", h.wrong)
	}
}

// releasing fails the held delivery, and its retry looks at whatever changed in the meantime
func (h *hookWorld) release() int {
	h.mu.Lock()
	held := h.held
	h.held = nil
	h.mu.Unlock()
	if held == nil {
		return 0
	}
	before := h.count(held.hook)
	close(held.release)
	held.wh.Close(context.Background())
	return h.count(held.hook) - before
}

func (h *hookWorld) count(id int64) int {
	h.mu.Lock()
	defer h.mu.Unlock()
	return h.arrivals[id]
}

func (h *hookWorld) total() int {
	h.mu.Lock()
	defer h.mu.Unlock()
	n := 0
	for _, c := range h.arrivals {
		n += c
	}
	return n
}

func (m *accessScenario) settingsAnswer(repo, actor syntax.DID) expected {
	m.lookupRefreshes(repo)
	if _, public := m.seen[repo]; !public {
		if m.member(repo, actor) {
			return answered
		}
		return refusedAsMissing
	}
	return m.publicPrivileged(repo, actor)
}

func (m *accessScenario) hookRequest(t accessTest, repo, actor syntax.DID, method syntax.NSID, fields map[string]any) (*httptest.ResponseRecorder, bool) {
	token := m.userToken(t, actor, method)
	switch m.settingsAnswer(repo, actor) {
	case refusedAsMissing:
		m.denyOn(t, repo, method, token, fields)
		return nil, false
	case forbidden:
		w := m.request(t, method, repo, token, fields)
		if w.Code != http.StatusForbidden || !strings.Contains(w.Body.String(), "AccessControl") {
			t.Fatalf("%s by a stranger on public %s: %d %s", method, repo, w.Code, w.Body)
		}
		return nil, false
	case unavailable:
		if w := m.request(t, method, repo, token, fields); !retryable(w) {
			t.Fatalf("%s on public %s the knot can't vouch for: %d %s", method, repo, w.Code, w.Body)
		}
		return nil, false
	}
	return m.request(t, method, repo, token, fields), true
}

func retryable(w *httptest.ResponseRecorder) bool {
	return w.Code == http.StatusServiceUnavailable && strings.Contains(w.Body.String(), "Unavailable")
}

func (m *accessScenario) pickHook(t *rapid.T, held bool) int64 {
	if h := m.hooks.held; h != nil && (held || rapid.Bool().Draw(t, "edit the held hook")) {
		return h.hook
	}
	ids := []int64{999999}
	for id := range m.hooks.hooks {
		ids = append(ids, id)
	}
	slices.Sort(ids)
	return rapid.SampledFrom(ids).Draw(t, "hook")
}

func (m *accessScenario) createHook(t accessTest, repo, actor syntax.DID) {
	h := m.hooks
	h.paths++
	path := fmt.Sprintf("/h/%d", h.paths)
	const method = org_tangled.WebhookCreateWebhookNSID
	w, ok := m.hookRequest(t, repo, actor, method, map[string]any{"url": h.srv.URL + path, "events": []string{"push"}})
	if !ok {
		return
	}
	var out org_tangled.WebhookCreateWebhook_Output
	if w.Code != http.StatusOK || json.Unmarshal(w.Body.Bytes(), &out) != nil {
		t.Fatalf("creating a hook on %s by %s: %d %s", repo, actor, w.Code, w.Body)
	}
	id, _ := strconv.ParseInt(out.Id, 10, 64)
	h.mu.Lock()
	h.hooks[id] = &modelHook{repo: repo, path: path, active: true, push: true}
	h.mu.Unlock()
}

func (m *accessScenario) editHook(t *rapid.T, repo syntax.DID, held bool) {
	actor := rapid.SampledFrom(accessPeople).Draw(t, "hook editor")
	ops := []string{"create", "create", "retarget", "disable", "enable", "unsubscribe", "subscribe", "delete"}
	if held {
		// the held hook is already active and subscribed, and enable and subscribe would change nothing
		actor, ops = m.ownerOf(repo), []string{"retarget", "disable", "unsubscribe", "delete"}
	}
	op := rapid.SampledFrom(ops).Draw(t, "hook op")
	h := m.hooks
	if op == "create" {
		m.createHook(t, repo, actor)
		return
	}
	id := m.pickHook(t, held)
	fields := map[string]any{"webhook": strconv.FormatInt(id, 10)}
	method := syntax.NSID(org_tangled.WebhookUpdateWebhookNSID)
	path := fmt.Sprintf("/h/%d", h.paths+1)
	switch op {
	case "retarget":
		fields["url"] = h.srv.URL + path
	case "disable", "enable":
		fields["active"] = op == "enable"
	case "unsubscribe":
		fields["events"] = []string{string(models.WebhookEventRepoRenamed)}
	case "subscribe":
		fields["events"] = []string{string(models.WebhookEventPush)}
	case "delete":
		method = org_tangled.WebhookDeleteWebhookNSID
	}
	w, ok := m.hookRequest(t, repo, actor, method, fields)
	if !ok {
		return
	}
	h.mu.Lock()
	defer h.mu.Unlock()
	hook := h.hooks[id]
	if hook == nil || hook.repo != repo {
		if w.Code != http.StatusNotFound || !strings.Contains(w.Body.String(), "WebhookNotFound") {
			t.Fatalf("%s of hook %d through %s: %d %s, want WebhookNotFound", op, id, repo, w.Code, w.Body)
		}
		return
	}
	if w.Code != http.StatusOK {
		t.Fatalf("%s of hook %d on %s by %s: %d %s", op, id, repo, actor, w.Code, w.Body)
	}
	switch op {
	case "retarget":
		h.paths++
		hook.path = path
	case "disable", "enable":
		hook.active = op == "enable"
	case "unsubscribe", "subscribe":
		hook.push = op == "subscribe"
	case "delete":
		delete(h.hooks, id)
	}
}

// a new delivery service per firing, and closing it is what waits out its sends and retries
func (m *accessScenario) freshWebhooks() *webhook.Service {
	wh := m.env.s.newWebhooks()
	m.env.s.wh = wh
	m.router = m.env.s.XrpcRouter()
	return wh
}

func (m *accessScenario) knotNotice(ctx context.Context, t accessTest, repo syntax.DID, push *org_tangled.EventPush) (repoaccess.KnotNotice, error) {
	knot := serviceauth.DidWeb(m.env.knot.host())
	const method = org_tangled.EventNotifyEventNSID
	signed := m.sign(t, m.keys[knot], jwt.MapClaims{"iss": knot.String(), "aud": m.env.spindleDid(), "lxm": method}, time.Minute)
	token, err := m.verifier.VerifyToken(ctx, signed, method)
	if err != nil {
		return repoaccess.KnotNotice{}, err
	}
	return m.env.s.repoAccess().KnotNotice(ctx, repo, token, push)
}

// the hook or the repo changes while a delivery is held, and the retry has to follow
func (m *accessScenario) crossing(t *rapid.T) {
	m.hookPush(t, true)
	if held := m.hooks.held; held != nil {
		repo := m.hooks.hooks[held.hook].repo
		switch rapid.SampledFrom([]string{"edit", "edit", "delete", "switch"}).Draw(t, "while held") {
		case "edit":
			m.editHook(t, repo, true)
		case "delete":
			m.deleteRepo(repo)
		case "switch":
			m.setSpindle(repo, "did:web:other-spindle.example")
		}
		if _, public := m.seen[repo]; public && len(m.feed) > 0 {
			m.deliver(t, len(m.feed)-1)
		}
	}
	m.releaseHook(t)
}

// skip-ci stops the push from starting a pipeline, and only the webhook fires
func (m *accessScenario) hookPush(t *rapid.T, holdOne bool) {
	repo := rapid.SampledFrom([]syntax.DID{testRepoDid, accessRepoB}).Draw(t, "pushed repo")
	actor := rapid.SampledFrom(accessPeople).Draw(t, "pusher")
	_, public := m.seen[repo]
	if public && m.facts(repo).spindle != m.env.spindleDid() {
		// the knot only notifies the spindle its manifest points to. no push reaches this one
		return
	}
	m.lookupRefreshes(repo)
	m.releaseHook(t)
	h := m.hooks
	if !slices.ContainsFunc(slices.Collect(maps.Values(h.hooks)), func(hook *modelHook) bool { return hook.repo == repo }) {
		m.createHook(t, repo, m.ownerOf(repo))
	}
	var want []int64
	if m.pushAllowed(repo, actor) {
		for id, hook := range h.hooks {
			if hook.repo == repo && hook.active && hook.push {
				want = append(want, id)
			}
		}
	}
	// a retry waits out the one second backoff, which keeps holds and failures rare
	hold := len(want) > 0 && (holdOne || rapid.IntRange(0, 9).Draw(t, "hold a delivery") == 0)
	fail := !hold && rapid.IntRange(0, 9).Draw(t, "first delivery fails") == 0
	h.mu.Lock()
	h.failNext, h.holdNext = fail, hold
	h.mu.Unlock()
	m.sequence++
	era := "public"
	if m.repoPrivate(repo) {
		era = "private"
	}
	actorRef := actor.String()
	push := &org_tangled.EventPush{Repo: repo.String(), Actor: &actorRef, OldSha: zeroSha, NewSha: fmt.Sprintf("%040x", m.sequence),
		Ref: fmt.Sprintf("refs/heads/%s-%d", era, m.sequence), PushOptions: []string{"skip-ci"}}
	ctx := context.Background()
	wh := m.freshWebhooks()
	before := h.total()
	if notice, err := m.knotNotice(ctx, t, repo, push); err == nil {
		_, _ = m.env.s.runPush(ctx, notice)
	}
	if hold {
		for range want {
			select {
			case <-h.arrived:
			case <-time.After(5 * time.Second):
				t.Fatalf("held push on %s: deliveries never arrived", repo)
			}
		}
	} else {
		wh.Close(ctx)
	}
	h.mu.Lock()
	h.holdNext = false
	retried := fail && !h.failNext
	h.failNext = false
	if h.held != nil {
		h.held.wh, h.held.owner, h.held.private = wh, m.ownerNow(repo), m.repoPrivate(repo)
	}
	h.mu.Unlock()
	h.check(t)
	got := h.total() - before
	extra := 0
	if retried {
		extra = 1
	}
	if got != len(want)+extra {
		t.Fatalf("push by %s to %s: %d deliveries, want %d to hooks %v (retry %d)", actor, repo, got, len(want), want, extra)
	}
	h.drain()
	if got > 0 {
		m.listDeliveriesOf(t, repo)
	}
}

func (h *hookWorld) drain() {
	for {
		select {
		case <-h.arrived:
		default:
			return
		}
	}
}

// the held retry only goes out if the hook and repo still match what it was held under
func (m *accessScenario) releaseHook(t accessTest) {
	h := m.hooks
	h.mu.Lock()
	held := h.held
	var want int
	if held != nil {
		hook := h.hooks[held.hook]
		if hook != nil && hook.active && hook.push && m.servedNow(hook.repo) && hook.path == held.path &&
			m.ownerNow(hook.repo) == held.owner && m.repoPrivate(hook.repo) == held.private {
			want = 1
		}
	}
	h.mu.Unlock()
	if held == nil {
		return
	}
	if got := h.release(); got != want {
		t.Fatalf("retry of held delivery to hook %d: %d arrivals, want %d", held.hook, got, want)
	}
	h.check(t)
	h.drain()
}

func (m *accessScenario) redeliver(t *rapid.T) {
	h := m.hooks
	h.mu.Lock()
	ids := slices.Sorted(maps.Keys(h.privateEra))
	h.mu.Unlock()
	if len(ids) == 0 {
		return
	}
	delivery := rapid.SampledFrom(ids).Draw(t, "delivery")
	stored, err := m.env.s.db.GetWebhookDelivery(delivery)
	if err != nil {
		return
	}
	hookID := stored.WebhookId
	actor := rapid.SampledFrom(accessPeople).Draw(t, "redeliverer")
	h.mu.Lock()
	hook := h.hooks[hookID]
	h.mu.Unlock()
	repo := accessRepoB
	if hook != nil {
		repo = hook.repo
	} else if rapid.Bool().Draw(t, "deleted hook through repo a") {
		repo = testRepoDid
	}
	m.releaseHook(t)
	wh := m.freshWebhooks()
	before := h.total()
	const method = org_tangled.WebhookRetryWebhookDeliveryNSID
	w, ok := m.hookRequest(t, repo, actor, method, map[string]any{"webhook": strconv.FormatInt(hookID, 10), "delivery": delivery})
	wh.Close(context.Background())
	h.check(t)
	if !ok {
		if got := h.total() - before; got != 0 {
			t.Fatalf("a refused redelivery sent %d requests", got)
		}
		return
	}
	h.mu.Lock()
	private := h.privateEra[delivery]
	h.mu.Unlock()
	switch {
	case hook == nil || hook.repo != repo:
		if w.Code != http.StatusNotFound || !strings.Contains(w.Body.String(), "WebhookNotFound") {
			t.Fatalf("redelivery to a hook %s doesn't have: %d %s", repo, w.Code, w.Body)
		}
	case private && !m.repoPrivate(repo) && !m.liveHistory(repo, actor):
		if w.Code != http.StatusNotFound || !strings.Contains(w.Body.String(), "DeliveryNotFound") {
			t.Fatalf("%s redelivered a private-era delivery of %s: %d %s", actor, repo, w.Code, w.Body)
		}
	case !hook.active:
		if w.Code != http.StatusConflict {
			t.Fatalf("redelivery to a disabled hook: %d %s", w.Code, w.Body)
		}
	case !hook.push:
		if w.Code != http.StatusConflict {
			t.Fatalf("redelivery to an unsubscribed hook: %d %s", w.Code, w.Body)
		}
	default:
		if w.Code != http.StatusOK {
			t.Fatalf("redelivery by %s on %s: %d %s", actor, repo, w.Code, w.Body)
		}
		if got := h.total() - before; got != 1 {
			t.Fatalf("redelivery by %s on %s: %d requests, want 1", actor, repo, got)
		}
	}
	h.drain()
}

// private-era deliveries stay with live members once the repo is public
func (m *accessScenario) listDeliveries(t *rapid.T) {
	m.listDeliveriesOf(t, rapid.SampledFrom([]syntax.DID{testRepoDid, accessRepoB}).Draw(t, "listed repo"))
}

func (m *accessScenario) listDeliveriesOf(t *rapid.T, repo syntax.DID) {
	actor := rapid.SampledFrom(accessPeople).Draw(t, "lister")
	h := m.hooks
	h.mu.Lock()
	var ids []string
	for id, hook := range h.hooks {
		if hook.repo == repo {
			ids = append(ids, strconv.FormatInt(id, 10))
		}
	}
	h.mu.Unlock()
	if len(ids) == 0 {
		return
	}
	const method = org_tangled.WebhookListWebhookDeliveriesNSID
	token := m.userToken(t, actor, method)
	get := func(repo syntax.DID) *httptest.ResponseRecorder {
		r := httptest.NewRequest(http.MethodGet, "/"+method+"?"+url.Values{"repo": {repo.String()}, "webhooks": ids, "limit": {"100"}}.Encode(), nil)
		r.Header.Set("Authorization", "Bearer "+token)
		w := httptest.NewRecorder()
		m.router.ServeHTTP(w, r)
		return w
	}
	switch m.settingsAnswer(repo, actor) {
	case refusedAsMissing:
		assertAccessMissing(t, get(repo), get(accessMissingRepo))
		return
	case forbidden:
		if w := get(repo); w.Code != http.StatusForbidden {
			t.Fatalf("a stranger listed deliveries of public %s: %d %s", repo, w.Code, w.Body)
		}
		return
	case unavailable:
		if w := get(repo); !retryable(w) {
			t.Fatalf("listing deliveries of public %s the knot can't vouch for: %d %s", repo, w.Code, w.Body)
		}
		return
	}
	w := get(repo)
	var out org_tangled.WebhookListWebhookDeliveries_Output
	if w.Code != http.StatusOK || json.Unmarshal(w.Body.Bytes(), &out) != nil {
		t.Fatalf("listing deliveries of %s by %s: %d %s", repo, actor, w.Code, w.Body)
	}
	history := m.repoPrivate(repo) || m.liveHistory(repo, actor)
	listed := make(map[string]bool)
	h.mu.Lock()
	defer h.mu.Unlock()
	for _, d := range out.Deliveries {
		if h.privateEra[d.Id] && !history {
			t.Fatalf("%s saw private-era delivery %s of %s", actor, d.Id, repo)
		}
		listed[d.Id] = true
	}
	// the other way round, nothing the lister may see can go missing
	for delivery, private := range h.privateEra {
		stored, err := m.env.s.db.GetWebhookDelivery(delivery)
		if err != nil || !slices.Contains(ids, strconv.FormatInt(stored.WebhookId, 10)) || private && !history {
			continue
		}
		if !listed[delivery] {
			t.Fatalf("%s listing deliveries of %s missed %s", actor, repo, delivery)
		}
	}
}

// the real scheduler, with each repo's snapshot from when it was registered
// dispatch asks for the same grant production does, then enqueues the model's spec instead of compiling git
func (m *accessScenario) newCron() {
	m.cron = &pipelineScheduler{db: m.env.s.db, l: slog.New(slog.DiscardHandler), byRepo: make(map[string][]*scheduledWorkflow),
		minimumInterval: time.Minute, concurrency: 1, now: m.clock.now, dispatchTimeout: time.Minute, dispatch: m.cronDispatch}
	if m.cronAt.IsZero() {
		m.cronAt = m.clock.now().UTC().Truncate(time.Minute)
	}
	for _, repo := range []syntax.DID{testRepoDid, accessRepoB} {
		stored, err := m.env.s.db.GetRepoByDid(repo)
		if err != nil {
			continue
		}
		schedule, err := workflow.ParseCron("* * * * *", "UTC", repo.String()+"\x00cron.yaml")
		if err != nil {
			panic(err)
		}
		m.cron.replaceCachedSchedules(repo.String(), []scheduledWorkflow{{
			repo: *stored, scheduledRepo: db.ScheduledRepo{RepoDid: repo.String(), Branch: "main", SHA: zeroSha},
			name: "cron.yaml", expression: "* * * * *", timezone: "UTC", schedule: schedule,
		}}, m.cronAt)
	}
}

type cronResult struct {
	repo syntax.DID
	id   models.PipelineId
	err  error
}

func (m *accessScenario) cronDispatch(ctx context.Context, repo db.Repo, _ db.ScheduledRepo, workflows []string, at time.Time) (models.PipelineId, error) {
	grant, err := m.env.s.repoAccess().ScheduleRun(ctx, repo.RepoDid, workflows, at)
	if err != nil {
		m.cronRuns = append(m.cronRuns, cronResult{repo: repo.RepoDid, err: err})
		return "", err
	}
	id, tpl, record := m.newRun(m.cronT, repo.RepoDid, m.ownerOf(repo.RepoDid))
	err = m.env.s.enqueueRun(ctx, grant, tpl, record, tpl.TriggerMetadata.Repo, false)
	m.cronRuns = append(m.cronRuns, cronResult{repo: repo.RepoDid, id: id, err: err})
	if err != nil {
		return "", err
	}
	return id, nil
}

// both repos fire every minute, and each run is judged by the repo's state now, not the cached snapshot
func (m *accessScenario) tick(t accessTest) {
	m.cronAt = m.cronAt.Add(time.Minute)
	m.cronT, m.cronRuns = t, nil
	m.cron.dispatchDue(context.Background(), m.cronAt)
	for _, run := range m.cronRuns {
		served := m.servedNow(run.repo)
		if (run.err == nil) != served {
			t.Fatalf("scheduled run of %s at %s: enqueued %v, want %v (%v)", run.repo, m.cronAt, run.err == nil, served, run.err)
		}
		var pipeline sql.NullString
		err := m.env.s.db.QueryRow(`select pipeline_id from schedule_runs where repo_did = ? and workflow = 'cron.yaml' and scheduled_at = ?`,
			run.repo.String(), m.cronAt.Unix()).Scan(&pipeline)
		if served && (err != nil || pipeline.String != run.id.String()) || !served && !errors.Is(err, sql.ErrNoRows) {
			t.Fatalf("schedule occurrence of %s at %s: %v (%v), want completed by an enqueued run or released", run.repo, m.cronAt, pipeline, err)
		}
		if run.err == nil {
			m.queued(queuedRun{id: run.id, repo: run.repo}, false)
		}
	}
}

// a restart keeps only the database, and nothing held in memory survives
// a crash right after claiming a job has to hand it back to the queue
func (m *accessScenario) restart(t accessTest, crashMidClaim bool) {
	m.releaseHook(t)
	if m.slow != nil {
		m.squeeze(t)
	}
	ctx := context.Background()
	old := m.env.s
	if crashMidClaim && len(m.queue) > 0 {
		if _, err := old.repoAccess().NextJob(ctx, map[string]int{}); err != nil {
			t.Fatalf("claiming before the crash: %v", err)
		}
	}
	if err := old.db.Close(); err != nil {
		t.Fatalf("closing the old database: %v", err)
	}
	d, err := db.Make(ctx, filepath.Join(filepath.Dir(old.cfg.Server.RepoDir), "spindle.db"))
	if err != nil {
		t.Fatalf("reopening the database: %v", err)
	}
	jc, err := jetstream.NewJetstreamClient("", nil, nil, old.l, d, false, false)
	if err != nil {
		t.Fatalf("restarting jetstream: %v", err)
	}
	s := &Spindle{l: old.l, db: d, vault: old.vault, stores: old.stores, jc: jc, n: ptr(notifier.New()), engs: old.engs,
		cfg: old.cfg, res: old.res, rootCtx: old.rootCtx, knots: m.newKnots()}
	s.access = repoaccess.NewLive(d, s.knots, &s.cfg.Server, s, m.clock.now)
	s.wh = s.newWebhooks()
	m.env.s = s
	if err := cleanupOrphanRepos(ctx, d, s.l); err != nil {
		t.Fatalf("startup cleanup: %v", err)
	}
	if err := s.recoverStartup(ctx); err != nil {
		t.Fatalf("startup recovery: %v", err)
	}
	m.router = s.XrpcRouter()
	m.running, m.debugRenew = nil, nil
	m.newCron()
	for _, queued := range m.queue {
		var claimed bool
		if err := d.QueryRow(`select claimed from jobs where pipeline_id = ?`, queued.id).Scan(&claimed); err != nil || claimed {
			t.Fatalf("run %s queued before the restart: claimed %v (%v), want it back on the queue", queued.id, claimed, err)
		}
	}
}

// after publish, a private-era run reads back as missing for everyone but a live member
func (m *accessScenario) probeProvenance(t accessTest, actor syntax.DID) {
	view, public := m.seen[testRepoDid]
	if !public || !view.served || len(m.privateEra) == 0 {
		return
	}
	const method = org_tangled.CiGetPipelineNSID
	id := m.privateEra[m.sequence%len(m.privateEra)]
	get := func(token string, pipeline models.PipelineId) *httptest.ResponseRecorder {
		r := httptest.NewRequest(http.MethodGet, "/"+method+"?"+url.Values{"repo": {testRepoDid.String()}, "pipeline": {pipeline.String()}}.Encode(), nil)
		if token != "" {
			r.Header.Set("Authorization", "Bearer "+token)
		}
		w := httptest.NewRecorder()
		m.router.ServeHTTP(w, r)
		return w
	}
	tokens := map[string]bool{"": false, m.userToken(t, actor, method): false}
	if minted := m.mintAt(t, testRepoDid, actor, method, time.Minute); minted != "" {
		tokens[minted] = m.liveHistory(testRepoDid, actor)
	}
	for token, history := range tokens {
		got := get(token, id)
		if history {
			if got.Code != http.StatusOK {
				t.Fatalf("live member %s lost private-era run %s: %d %s", actor, id, got.Code, got.Body)
			}
			continue
		}
		if token != "" && m.blockedActor(actor) {
			continue
		}
		missing := get(token, "3mzzzzzzzzzzz")
		if missing.Code != http.StatusNotFound || got.Code != missing.Code || !reflect.DeepEqual(got.Header(), missing.Header()) || !bytes.Equal(got.Body.Bytes(), missing.Body.Bytes()) {
			t.Fatalf("%s read private-era run %s after publish: %d %s; a missing run: %d %s", actor, id, got.Code, got.Body, missing.Code, missing.Body)
		}
	}
}
