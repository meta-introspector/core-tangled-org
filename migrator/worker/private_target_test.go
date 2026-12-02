package worker

import (
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"strconv"
	"strings"
	"sync"
	"sync/atomic"
	"testing"
	"time"

	"github.com/bluesky-social/indigo/atproto/atcrypto"
	"github.com/bluesky-social/indigo/atproto/auth"
	indigooauth "github.com/bluesky-social/indigo/atproto/auth/oauth"
	"github.com/bluesky-social/indigo/atproto/identity"
	"github.com/bluesky-social/indigo/atproto/syntax"
	"tangled.org/core/api/org_tangled"
	"tangled.org/core/log"
	"tangled.org/core/migrator/config"
	"tangled.org/core/migrator/db"
	migratoroauth "tangled.org/core/migrator/oauth"
)

const (
	privateTestName   = "HiddenRepo"
	privateTestRkey   = "hiddenrepo"
	privateTestRepo   = "did:plc:private"
	privateTestOwner  = "did:plc:alice"
	privateTestPocket = "did:web:pocket.example"
	privateTestGet    = "com.bad-example.pocket.getRecord"
	privateTestPut    = "com.bad-example.pocket.putRecord"
	privateTestSource = "https://git.example.test/alice/project.git"
)

func TestPrivateDestinationStaysOffThePDS(t *testing.T) {
	for _, tc := range []struct {
		name        string
		resume      bool
		declared    string
		earlier     bool
		public      bool
		createCode  int
		describe    string
		wantCreates int32
		wantStatus  db.JobStatus
		wantWrites  int32
	}{
		{name: "create", wantCreates: 1, wantStatus: db.StatusCompleted, wantWrites: 1},
		{name: "resume", resume: true, declared: privateTestRepo, wantStatus: db.StatusCompleted},
		{name: "occupied pocket name", resume: true, declared: "did:plc:unrelated", wantStatus: db.StatusQueued},
		{name: "adopt", earlier: true, wantStatus: db.StatusCompleted, wantWrites: 1},
		{name: "conflict", earlier: true, createCode: 409, wantCreates: 1, wantStatus: db.StatusCompleted, wantWrites: 1},
		{name: "cannot adopt a public target", earlier: true, public: true, createCode: 409, wantCreates: 1, wantStatus: db.StatusFailed},
		{name: "knot without private repos", describe: `{"did":"did:web:knot","version":"v1","capabilities":["tangled1.0","knot-acl"]}`, wantStatus: db.StatusFailed},
		{name: "knot without describeKnot", describe: "404", wantStatus: db.StatusFailed},
		{name: "knot that can't describe itself", describe: "500", wantStatus: db.StatusQueued},
	} {
		t.Run(tc.name, func(t *testing.T) {
			pool, database, cfg := setupTestWorker(t, &fakeRunner{}, nil)
			network := &privateImportNetwork{t: t, createCode: tc.createCode, declared: tc.declared, describe: tc.describe}
			pool.knot = network.client(database, cfg)

			ctx := t.Context()
			in := batchInput(nil, false)
			in.Jobs[0] = db.CreateJobInput{Name: privateTestName, KnotDid: network.knotDid, SourceURL: privateTestSource, PrivateTarget: true}
			if tc.earlier {
				earlier := in
				earlier.ID, earlier.RequestID = "earlier", "earlier"
				attempt := in.Jobs[0]
				attempt.RepoDid, attempt.PrivateTarget = privateTestRepo, !tc.public
				earlier.Jobs = []db.CreateJobInput{attempt}
				job, _ := claimOne(t, database, earlier)
				if err := database.UpdateJobStatus(ctx, job.ID, db.StatusFailed, nil); err != nil {
					t.Fatal(err)
				}
			}
			if tc.resume {
				in.Jobs[0].RepoDid = privateTestRepo
			}
			job, batch := claimOne(t, database, in)
			pool.executeJob(ctx, job, batch)
			result, _, err := database.GetJob(ctx, job.ID)
			if err != nil {
				t.Fatal(err)
			}
			if result.Status != tc.wantStatus {
				t.Fatalf("job status = %s, want %s (error: %v)", result.Status, tc.wantStatus, result.Error)
			}
			if creates, writes := network.creates.Load(), network.writes.Load(); creates != tc.wantCreates || writes != tc.wantWrites {
				t.Fatalf("createRepo calls = %d, pocket writes = %d, want %d and %d", creates, writes, tc.wantCreates, tc.wantWrites)
			}
		})
	}
}

type privateImportNetwork struct {
	t          *testing.T
	userKey    atcrypto.PrivateKey
	knotDid    string
	createCode int
	declared   string
	describe   string
	creates    atomic.Int32
	polls      atomic.Int32
	writes     atomic.Int32
	tokens     sync.Map
}

func (n *privateImportNetwork) client(database *db.DB, cfg *config.Config) *migratoroauth.Client {
	t := n.t
	t.Helper()
	var err error
	n.userKey, err = atcrypto.GeneratePrivateKeyP256()
	if err != nil {
		t.Fatal(err)
	}
	dpopKey, err := atcrypto.GeneratePrivateKeyP256()
	if err != nil {
		t.Fatal(err)
	}
	knot := httptest.NewTLSServer(http.HandlerFunc(n.knot))
	t.Cleanup(knot.Close)
	n.knotDid = "did:web:" + strings.ReplaceAll(strings.TrimPrefix(knot.URL, "https://"), ":", "%3A")
	transport := http.DefaultTransport
	http.DefaultTransport = knot.Client().Transport
	t.Cleanup(func() { http.DefaultTransport = transport })
	pds := httptest.NewServer(http.HandlerFunc(n.pds))
	t.Cleanup(pds.Close)
	bobbin := httptest.NewServer(http.HandlerFunc(n.pocket))
	t.Cleanup(bobbin.Close)

	cfg.PocketServiceDid, cfg.BobbinURL, cfg.AllowPrivateNetworks = privateTestPocket, bobbin.URL, true
	directory := identity.NewMockDirectory()
	directory.Insert(identity.Identity{
		DID: syntax.DID(privateTestOwner),
		Services: map[string]identity.ServiceEndpoint{
			"atproto_pds": {Type: "AtprotoPersonalDataServer", URL: pds.URL},
		},
	})
	client, err := migratoroauth.NewClient(cfg, database, directory, log.New("test-privacy"))
	if err != nil {
		t.Fatal(err)
	}
	metadata := httptest.NewRecorder()
	client.Routes().ServeHTTP(metadata, httptest.NewRequest(http.MethodGet, "/oauth-client-metadata.json", nil))
	var document struct{ Scope string }
	if err := json.Unmarshal(metadata.Body.Bytes(), &document); err != nil {
		t.Fatal(err)
	}
	store := migratoroauth.NewStore(database, cfg.ParsedMasterKey)
	if err := store.SaveSession(t.Context(), indigooauth.ClientSessionData{
		AccountDID: syntax.DID(privateTestOwner), SessionID: "session", HostURL: pds.URL, AuthServerURL: pds.URL,
		AuthServerTokenEndpoint: pds.URL + "/oauth/token", Scopes: strings.Fields(document.Scope),
		AccessToken: "pds-oauth", RefreshToken: "pds-refresh", DPoPPrivateKeyMultibase: dpopKey.Multibase(),
	}); err != nil {
		t.Fatal(err)
	}
	return client
}

func (n *privateImportNetwork) audience(lxm string) string {
	switch lxm {
	case org_tangled.RepoCreateRepoNSID:
		return n.knotDid
	case org_tangled.RepoGetImportStatusNSID:
		return n.knotDid + "#tangled_knot"
	case privateTestGet, privateTestPut:
		return privateTestPocket + "#tangled_pocket"
	default:
		return ""
	}
}

func (n *privateImportNetwork) pds(w http.ResponseWriter, r *http.Request) {
	q := r.URL.Query()
	aud, lxm := q.Get("aud"), q.Get("lxm")
	_, expErr := strconv.ParseInt(q.Get("exp"), 10, 64)
	if r.Method != http.MethodGet || r.URL.Path != "/xrpc/com.atproto.server.getServiceAuth" ||
		len(q) != 3 || len(q["aud"]) != 1 || len(q["lxm"]) != 1 || len(q["exp"]) != 1 || expErr != nil ||
		r.ContentLength != 0 || aud == "" || n.audience(lxm) != aud || r.Header.Get("atproto-proxy") != "" {
		n.t.Errorf("unexpected request to the owner's pds: %s %s", r.Method, r.URL)
		http.NotFound(w, r)
		return
	}
	method := syntax.NSID(lxm)
	token, err := auth.SignServiceAuth(syntax.DID(privateTestOwner), aud, time.Minute, &method, n.userKey)
	if err != nil {
		n.t.Error(err)
		http.Error(w, "signing failed", http.StatusInternalServerError)
		return
	}
	n.tokens.Store("Bearer "+token, lxm)
	_ = json.NewEncoder(w).Encode(map[string]string{"token": token})
}

func (n *privateImportNetwork) checkToken(r *http.Request, method string) {
	if granted, ok := n.tokens.Load(r.Header.Get("Authorization")); !ok || granted != method || r.Header.Get("atproto-proxy") != "" {
		n.t.Errorf("wrong authorization for %s", method)
	}
}

func (n *privateImportNetwork) knot(w http.ResponseWriter, r *http.Request) {
	method := strings.TrimPrefix(r.URL.Path, "/xrpc/")
	if method == org_tangled.KnotDescribeKnotNSID {
		n.describeKnot(w)
		return
	}
	n.checkToken(r, method)
	switch method {
	case org_tangled.RepoCreateRepoNSID:
		n.creates.Add(1)
		var input org_tangled.RepoCreateRepo_Input
		if err := json.NewDecoder(r.Body).Decode(&input); err != nil || input.Name != privateTestName || input.Private == nil || !*input.Private {
			n.t.Errorf("unexpected createRepo input: %+v, err=%v", input, err)
		}
		if n.createCode != 0 {
			w.WriteHeader(n.createCode)
			return
		}
		_ = json.NewEncoder(w).Encode(map[string]string{"did": privateTestRepo})
	case org_tangled.RepoGetImportStatusNSID:
		if r.URL.Query().Get("repo") != privateTestRepo {
			n.t.Errorf("import status was queried for the wrong repo: %s", r.URL)
		}
		status := migratoroauth.ImportPresent
		if n.polls.Add(1) == 1 && n.createCode == 409 {
			status = migratoroauth.ImportFailed
		}
		_ = json.NewEncoder(w).Encode(map[string]string{"status": status})
	default:
		n.t.Errorf("unexpected knot request: %s", r.URL)
		http.NotFound(w, r)
	}
}

func (n *privateImportNetwork) describeKnot(w http.ResponseWriter) {
	switch n.describe {
	case "":
		_, _ = w.Write([]byte(`{"did":"did:web:knot","version":"v1","capabilities":["tangled1.0","knot-private-repos"]}`))
	case "404", "500":
		code, _ := strconv.Atoi(n.describe)
		w.WriteHeader(code)
	default:
		_, _ = w.Write([]byte(n.describe))
	}
}

func (n *privateImportNetwork) pocket(w http.ResponseWriter, r *http.Request) {
	method := strings.TrimPrefix(r.URL.Path, "/xrpc/")
	n.checkToken(r, method)
	switch method {
	case privateTestGet:
		if q := r.URL.Query(); r.Method != http.MethodGet || len(q) != 2 ||
			q.Get("collection") != org_tangled.RepoDeclarationNSID || q.Get("rkey") != privateTestRkey {
			n.t.Errorf("wrong pocket lookup: %s %s", r.Method, r.URL)
		}
		if n.declared != "" {
			_ = json.NewEncoder(w).Encode(map[string]any{"value": map[string]string{"repo": n.declared}})
			return
		}
		w.WriteHeader(http.StatusNotFound)
		_, _ = w.Write([]byte(`{"error":"RecordNotFound"}`))
	case privateTestPut:
		n.writes.Add(1)
		var input struct {
			Collection string
			Rkey       string
			Record     org_tangled.RepoDeclaration
		}
		decoder := json.NewDecoder(r.Body)
		decoder.DisallowUnknownFields()
		err := decoder.Decode(&input)
		if err != nil || r.Method != http.MethodPost || input.Collection != org_tangled.RepoDeclarationNSID || input.Rkey != privateTestRkey ||
			input.Record.LexiconTypeID != org_tangled.RepoDeclarationNSID || input.Record.Repo != privateTestRepo {
			n.t.Errorf("wrong pocket declaration: %+v, err=%v", input, err)
		}
		if _, err := time.Parse(time.RFC3339, input.Record.CreatedAt); err != nil {
			n.t.Error(err)
		}
		w.WriteHeader(http.StatusOK)
	default:
		n.t.Errorf("unexpected request to bobbin: %s", r.URL)
		http.NotFound(w, r)
	}
}
