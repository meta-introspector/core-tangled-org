package oauth

import (
	"context"
	"crypto/rand"
	"encoding/base64"
	"encoding/json"
	"errors"
	"net/http"
	"net/http/cgi"
	"net/http/httptest"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"sync"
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
)

const testOwner = "did:plc:alice"

type serviceTokenCall struct {
	aud string
	lxm string
}

// stands in for the owner's pds and the knot, which share one server
type fakeNetwork struct {
	mu          sync.Mutex
	tokenCalls  []serviceTokenCall
	knotClaims  map[string]map[string]any
	createInput org_tangled.RepoCreateRepo_Input
	createCode  int
	git         http.Handler
	declaration string
	writes      []map[string]any
}

func newKnotTestClient(t *testing.T, network *fakeNetwork) (*Client, string) {
	t.Helper()
	store, database := testStore(t)
	userDID := syntax.DID(testOwner)
	userKey, err := atcrypto.GeneratePrivateKeyP256()
	if err != nil {
		t.Fatal(err)
	}
	dpopKey, err := atcrypto.GeneratePrivateKeyP256()
	if err != nil {
		t.Fatal(err)
	}
	network.knotClaims = map[string]map[string]any{}

	server := httptest.NewTLSServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		network.mu.Lock()
		defer network.mu.Unlock()
		switch r.URL.Path {
		case "/oauth/token":
			_ = json.NewEncoder(w).Encode(indigooauth.TokenResponse{
				Subject: userDID.String(), Scope: strings.Join(scopes, " "),
				AccessToken: "pds-oauth-refreshed", RefreshToken: "refresh-next",
			})

		case "/xrpc/com.atproto.server.getServiceAuth":
			if r.Header.Get("DPoP") == "" {
				t.Error("PDS call omitted the DPoP proof")
			}
			aud, lxm := r.URL.Query().Get("aud"), r.URL.Query().Get("lxm")
			parsed, err := syntax.ParseNSID(lxm)
			if err != nil {
				http.Error(w, err.Error(), http.StatusBadRequest)
				return
			}
			network.tokenCalls = append(network.tokenCalls, serviceTokenCall{aud: aud, lxm: lxm})
			token, err := auth.SignServiceAuth(userDID, aud, time.Minute, &parsed, userKey)
			if err != nil {
				http.Error(w, err.Error(), http.StatusInternalServerError)
				return
			}
			_ = json.NewEncoder(w).Encode(map[string]string{"token": token})

		case "/xrpc/" + org_tangled.RepoCreateRepoNSID:
			claims, ok := bearerClaims(r.Header.Get("Authorization"))
			if !ok {
				t.Errorf("createRepo authorization = %q", r.Header.Get("Authorization"))
			}
			network.knotClaims[org_tangled.RepoCreateRepoNSID] = claims
			if network.createCode != 0 {
				w.WriteHeader(network.createCode)
				_, _ = w.Write([]byte("no"))
				return
			}
			_ = json.NewDecoder(r.Body).Decode(&network.createInput)
			did := "did:plc:created"
			_ = json.NewEncoder(w).Encode(org_tangled.RepoCreateRepo_Output{Did: &did})

		case "/xrpc/com.atproto.repo.getRecord":
			if network.declaration == "" {
				w.WriteHeader(http.StatusNotFound)
				return
			}
			_ = json.NewEncoder(w).Encode(map[string]any{"value": map[string]any{"repo": network.declaration}})

		case "/xrpc/com.atproto.repo.createRecord":
			var body map[string]any
			_ = json.NewDecoder(r.Body).Decode(&body)
			network.writes = append(network.writes, body)
			_ = json.NewEncoder(w).Encode(map[string]any{"uri": "at://x", "cid": "bafy"})

		default:
			if network.git != nil {
				network.git.ServeHTTP(w, r)
				return
			}
			http.NotFound(w, r)
		}
	}))
	t.Cleanup(server.Close)

	rawKey := make([]byte, 32)
	_, _ = rand.Read(rawKey)
	serviceKey, err := atcrypto.GeneratePrivateKeyP256()
	if err != nil {
		t.Fatal(err)
	}
	cfg := &config.Config{
		Hostname: "migrator.example.com", PrivateKey: serviceKey.Multibase(),
		MasterKey: base64.StdEncoding.EncodeToString(rawKey), WorkDir: t.TempDir(),
	}
	if err := cfg.Validate(); err != nil {
		t.Fatal(err)
	}
	dir := identity.NewMockDirectory()
	dir.Insert(identity.Identity{
		DID: userDID,
		Services: map[string]identity.ServiceEndpoint{
			"atproto_pds": {Type: "AtprotoPersonalDataServer", URL: server.URL},
		},
	})
	client, err := NewClient(cfg, database, dir, log.New("oauth-client-test"))
	if err != nil {
		t.Fatal(err)
	}
	client.app.Client = server.Client()
	client.http = server.Client()
	client.store = store
	client.app.Store = store
	if err := store.SaveSession(context.Background(), indigooauth.ClientSessionData{
		AccountDID: userDID, SessionID: "session", HostURL: server.URL, AuthServerURL: server.URL,
		AuthServerTokenEndpoint: server.URL + "/oauth/token", Scopes: scopes,
		AccessToken: "pds-oauth-old", RefreshToken: "refresh-old", DPoPPrivateKeyMultibase: dpopKey.Multibase(),
	}); err != nil {
		t.Fatal(err)
	}
	host := strings.TrimPrefix(server.URL, "https://")
	return client, "did:web:" + strings.ReplaceAll(host, ":", "%3A")
}

func bearerClaims(header string) (map[string]any, bool) {
	if !strings.HasPrefix(header, "Bearer ") {
		return nil, false
	}
	parts := strings.Split(strings.TrimPrefix(header, "Bearer "), ".")
	if len(parts) != 3 {
		return nil, false
	}
	raw, err := base64.RawURLEncoding.DecodeString(parts[1])
	if err != nil {
		return nil, false
	}
	var claims map[string]any
	if err := json.Unmarshal(raw, &claims); err != nil {
		return nil, false
	}
	return claims, true
}

func TestCreateRepoSpeaksAsTheOwnerToTheKnot(t *testing.T) {
	network := &fakeNetwork{}
	client, knotDID := newKnotTestClient(t, network)

	long := strings.Repeat("é", 200)
	repoDID, err := client.CreateRepo(context.Background(), testOwner, knotDID, "MyRepo", long, "https://github.com/alice/repo.git")
	if err != nil {
		t.Fatal(err)
	}
	if repoDID != "did:plc:created" {
		t.Fatalf("created repo = %q", repoDID)
	}

	if want := []serviceTokenCall{{aud: knotDID, lxm: org_tangled.RepoCreateRepoNSID}}; len(network.tokenCalls) != 1 || network.tokenCalls[0] != want[0] {
		t.Fatalf("getServiceAuth calls = %+v, want %+v", network.tokenCalls, want)
	}
	claims := network.knotClaims[org_tangled.RepoCreateRepoNSID]
	if claims["iss"] != testOwner || claims["aud"] != knotDID || claims["lxm"] != org_tangled.RepoCreateRepoNSID {
		t.Fatalf("knot claims = %+v", claims)
	}
	in := network.createInput
	if in.Name != "MyRepo" {
		t.Fatalf("createRepo input = %+v", in)
	}
	if in.Description == nil || len([]rune(*in.Description)) != 140 {
		t.Fatalf("description = %v, want it cut to the knot's 140", in.Description)
	}
	if in.Source == nil || in.Source.RepoDefs_SourceExternal == nil || in.Source.RepoDefs_SourceExternal.Uri != "https://github.com/alice/repo.git" {
		t.Fatalf("source = %+v, want the knot told to import the url", in.Source)
	}
}

func TestCreateRepoOmitsABlankDescription(t *testing.T) {
	network := &fakeNetwork{}
	client, knotDID := newKnotTestClient(t, network)
	if _, err := client.CreateRepo(context.Background(), testOwner, knotDID, "repo", "  ", "https://github.com/alice/repo.git"); err != nil {
		t.Fatal(err)
	}
	if in := network.createInput; in.Description != nil {
		t.Fatalf("createRepo input = %+v, want no description", in)
	}
}

func TestCreateRepoConflictIsErrRepoExists(t *testing.T) {
	network := &fakeNetwork{createCode: http.StatusConflict}
	client, knotDID := newKnotTestClient(t, network)
	_, err := client.CreateRepo(context.Background(), testOwner, knotDID, "repo", "", "https://github.com/alice/repo.git")
	if !errors.Is(err, ErrRepoExists) {
		t.Fatalf("error = %v, want ErrRepoExists", err)
	}
}

func TestContentIsPresentOnceTheKnotListsRefs(t *testing.T) {
	gitPath, err := exec.LookPath("git")
	if err != nil {
		t.Skip("git not installed")
	}
	git := func(dir string, args ...string) string {
		t.Helper()
		cmd := exec.Command(gitPath, args...)
		cmd.Dir = dir
		cmd.Env = append(os.Environ(), "GIT_CONFIG_NOSYSTEM=1", "GIT_CONFIG_GLOBAL=/dev/null",
			"GIT_AUTHOR_NAME=t", "GIT_AUTHOR_EMAIL=t@t", "GIT_COMMITTER_NAME=t", "GIT_COMMITTER_EMAIL=t@t")
		out, err := cmd.Output()
		if err != nil {
			t.Fatalf("git %v: %v", args, err)
		}
		return strings.TrimSpace(string(out))
	}
	root := t.TempDir()
	repo := filepath.Join(root, "did:plc:created")
	git(root, "init", "-q", "--bare", "did:plc:created")

	network := &fakeNetwork{git: &cgi.Handler{
		Path: gitPath,
		Args: []string{"http-backend"},
		Env:  []string{"GIT_PROJECT_ROOT=" + root, "GIT_HTTP_EXPORT_ALL=1", "GIT_CONFIG_NOSYSTEM=1", "GIT_CONFIG_GLOBAL=/dev/null"},
	}}
	client, knotDID := newKnotTestClient(t, network)
	if got, err := client.Content(context.Background(), knotDID, "did:plc:created"); err != nil || got != "pending" {
		t.Fatalf("content of an empty repo = %q, %v; want pending", got, err)
	}
	// the empty tree, committed straight into the bare repo
	commit := git(repo, "commit-tree", "-m", "x", "4b825dc642cb6eb9a060e54bf8d69288fbee4904")
	git(repo, "update-ref", "refs/heads/main", commit)
	if got, err := client.Content(context.Background(), knotDID, "did:plc:created"); err != nil || got != "present" {
		t.Fatalf("content with a branch = %q, %v; want present", got, err)
	}
	if _, err := client.Content(context.Background(), knotDID, "did:plc:missing"); err == nil {
		t.Fatal("an unknown repo answered without an error")
	}
}

func TestPutRepoRecordWritesTheDeclarationUnderTheLowercasedName(t *testing.T) {
	network := &fakeNetwork{}
	client, _ := newKnotTestClient(t, network)
	if err := client.PutRepoRecord(context.Background(), testOwner, "MyRepo", "did:plc:new"); err != nil {
		t.Fatal(err)
	}
	if len(network.writes) != 1 {
		t.Fatalf("record writes = %v, want one", network.writes)
	}
	write := network.writes[0]
	record, _ := write["record"].(map[string]any)
	if write["collection"] != org_tangled.RepoDeclarationNSID || write["rkey"] != "myrepo" || write["repo"] != testOwner {
		t.Fatalf("write = %v", write)
	}
	if record["$type"] != org_tangled.RepoDeclarationNSID || record["repo"] != "did:plc:new" || record["createdAt"] == "" {
		t.Fatalf("record = %v", record)
	}
}

func TestPutRepoRecordSameRepoDidIsIdempotent(t *testing.T) {
	network := &fakeNetwork{declaration: "did:plc:same"}
	client, _ := newKnotTestClient(t, network)
	if err := client.PutRepoRecord(context.Background(), testOwner, "repo", "did:plc:same"); err != nil {
		t.Fatalf("PutRepoRecord error = %v, want idempotent success", err)
	}
	if len(network.writes) != 0 {
		t.Fatalf("record writes = %v, want no duplicate", network.writes)
	}
}

func TestPutRepoRecordDifferentRepoDidIsError(t *testing.T) {
	network := &fakeNetwork{declaration: "did:plc:other"}
	client, _ := newKnotTestClient(t, network)
	err := client.PutRepoRecord(context.Background(), testOwner, "repo", "did:plc:new")
	if err == nil || !strings.Contains(err.Error(), "already names repository did:plc:other") {
		t.Fatalf("PutRepoRecord error = %v, want error naming the other repo", err)
	}
	if len(network.writes) != 0 {
		t.Fatalf("record writes = %v, want the declaration left alone", network.writes)
	}
}
