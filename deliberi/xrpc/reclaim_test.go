package xrpc

import (
	"encoding/json"
	"io"
	"log/slog"
	"net/http"
	"net/http/httptest"
	"slices"
	"strings"
	"sync/atomic"
	"testing"
	"time"

	"github.com/bluesky-social/indigo/atproto/identity"
	"github.com/bluesky-social/indigo/atproto/syntax"
	config "tangled.org/core/deliberi/config"
	db "tangled.org/core/deliberi/db"
	"tangled.org/core/deliberi/mailer"
	"tangled.org/core/deliberi/models"
	"tangled.org/core/hostutil"
	"tangled.org/core/idresolver"
)

const (
	ghostDid   = "did:plc:ghost"
	heldEmail  = "taken@example.com"
	ghostSpare = "spare@example.com"
	addNsid    = "org.tangled.temp.account.addEmail"
)

type reclaimEnv struct {
	router http.Handler
	d      *db.DB
	kv     *kvRecorder
	sign   func(string) string
	hits   *atomic.Int32
	pds    *httptest.Server
}

// serves ghostDid's pds from handler. dev lifts the ssrf guard so the loopback
// test server is reachable, the ssrf tests turn it off
func newReclaimEnv(t *testing.T, dev bool, handler http.HandlerFunc) *reclaimEnv {
	t.Helper()
	hits := &atomic.Int32{}
	pds := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		hits.Add(1)
		handler(w, r)
	}))
	t.Cleanup(pds.Close)
	env := newReclaimEnvAt(t, dev, pds.URL, hits)
	env.pds = pds
	return env
}

func newReclaimEnvAt(t *testing.T, dev bool, pdsURL string, hits *atomic.Int32) *reclaimEnv {
	t.Helper()
	dir := identity.NewMockDirectory()
	ident := identity.Identity{DID: syntax.DID(ghostDid)}
	if pdsURL != "" {
		ident.Services = map[string]identity.ServiceEndpoint{
			"atproto_pds": {Type: "AtprotoPersonalDataServer", URL: pdsURL},
		}
	}
	dir.Insert(ident)

	rec := &kvRecorder{}
	_, router, d, sign := newTestXrpcFull(t, func(x *Xrpc) {
		x.Config.Dev = dev
		x.KV = rec
		x.Sender = mailer.New(config.ResendConfig{}, slog.New(slog.NewTextHandler(io.Discard, nil)))
		x.IdResolver = idresolver.NewMockResolver(dir)
		x.PdsProbe = hostutil.SafeClient(dev, 150*time.Millisecond)
		if !dev {
			x.PdsProbe = NewPdsProbe(false)
		}
	})
	for _, e := range []models.Email{
		{Did: ghostDid, Address: heldEmail, Verified: true, Primary: true},
		{Did: ghostDid, Address: ghostSpare, Verified: false},
	} {
		if err := db.AddEmail(d, e); err != nil {
			t.Fatalf("AddEmail: %v", err)
		}
	}
	return &reclaimEnv{router: router, d: d, kv: rec, sign: sign, hits: hits}
}

func repoStatus(status string, active bool) http.HandlerFunc {
	return func(w http.ResponseWriter, r *http.Request) {
		body := map[string]any{"did": r.URL.Query().Get("did"), "active": active}
		if status != "" {
			body["status"] = status
		}
		json.NewEncoder(w).Encode(body)
	}
}

func xrpcFailure(code int, tag string) http.HandlerFunc {
	return func(w http.ResponseWriter, r *http.Request) {
		w.WriteHeader(code)
		if tag != "" {
			json.NewEncoder(w).Encode(map[string]string{"error": tag, "message": "nope"})
		}
	}
}

func (e *reclaimEnv) add(t *testing.T) (code int, mail string) {
	t.Helper()
	mail = captureStdout(t, func() {
		code = postJSON(t, e.router, addNsid, `{"email":"`+heldEmail+`"}`, e.sign).Code
	})
	return code, mail
}

func (e *reclaimEnv) assertHeld(t *testing.T) {
	t.Helper()
	got, err := db.GetAllEmails(e.d, ghostDid)
	if err != nil {
		t.Fatalf("GetAllEmails: %v", err)
	}
	if len(got) != 2 {
		t.Errorf("ghost emails = %d, want 2 untouched", len(got))
	}
	if mine, _ := db.GetAllEmails(e.d, testActor); len(mine) != 0 {
		t.Errorf("caller gained rows %+v for a held address", mine)
	}
	e.kv.assertIdle(t)
}

func (e *reclaimEnv) assertReclaimed(t *testing.T, mail string) {
	t.Helper()
	if left, _ := db.GetAllEmails(e.d, ghostDid); len(left) != 0 {
		t.Errorf("ghost still holds %+v", left)
	}
	row := emailByAddress(t, e.d, testActor, heldEmail)
	if row.Verified || row.Primary {
		t.Errorf("reclaimed row = %+v, want unverified and non-primary", row)
	}
	assertVerificationToken(t, row.VerificationCode)
	if !strings.Contains(mail, heldEmail) || !strings.Contains(mail, "/verify/email?token="+row.VerificationCode) {
		t.Errorf("verification mail missing address or link; emitted:\n%s", mail)
	}
	_, _, deletes := e.kv.snapshot()
	slices.Sort(deletes)
	want := []string{"__primary:" + ghostDid, ghostSpare, heldEmail}
	if !slices.Equal(deletes, want) {
		t.Errorf("KV deletes = %v, want %v", deletes, want)
	}
	emailDids, primaries, _ := e.kv.snapshot()
	if len(emailDids) != 0 || len(primaries) != 0 {
		t.Errorf("unexpected KV puts: %v %v", emailDids, primaries)
	}
}

func TestAddEmailKeepsHeldAddressUnlessDeletionIsDefinitive(t *testing.T) {
	slow := func(w http.ResponseWriter, r *http.Request) {
		select {
		case <-r.Context().Done():
		case <-time.After(2 * time.Second):
		}
	}
	cases := map[string]http.HandlerFunc{
		"active":                  repoStatus("", true),
		"active with a status":    repoStatus("deleted", true),
		"deactivated":             repoStatus("deactivated", false),
		"takendown":               repoStatus("takendown", false),
		"suspended":               repoStatus("suspended", false),
		"desynchronized":          repoStatus("desynchronized", false),
		"throttled":               repoStatus("throttled", false),
		"unknown status":          repoStatus("vanished", false),
		"inactive without status": repoStatus("", false),
		"500":                     xrpcFailure(500, ""),
		"502":                     xrpcFailure(502, ""),
		"503":                     xrpcFailure(503, "Unavailable"),
		"429":                     xrpcFailure(429, "RateLimitExceeded"),
		"404":                     xrpcFailure(404, "RepoNotFound"),
		"401":                     xrpcFailure(401, "AuthRequired"),
		"400 other error":         xrpcFailure(400, "InvalidRequest"),
		"400 without json":        xrpcFailure(400, ""),
		"timeout":                 slow,
		"200 not json": func(w http.ResponseWriter, r *http.Request) {
			w.Write([]byte("<html>maintenance</html>"))
		},
		"200 for another did": func(w http.ResponseWriter, r *http.Request) {
			json.NewEncoder(w).Encode(map[string]any{"did": "did:plc:someoneelse", "active": false, "status": "deleted"})
		},
		"200 without did": func(w http.ResponseWriter, r *http.Request) {
			json.NewEncoder(w).Encode(map[string]any{"active": false, "status": "deleted"})
		},
		"200 without active": func(w http.ResponseWriter, r *http.Request) {
			json.NewEncoder(w).Encode(map[string]any{"did": ghostDid, "status": "deleted"})
		},
		"redirect": func(w http.ResponseWriter, r *http.Request) {
			http.Redirect(w, r, "/elsewhere", http.StatusFound)
		},
		"oversized body": func(w http.ResponseWriter, r *http.Request) {
			w.Write([]byte(`{"did":"` + ghostDid + `","active":false,"status":"deleted","pad":"` + strings.Repeat("x", 64<<10) + `"}`))
		},
	}
	for name, handler := range cases {
		t.Run(name, func(t *testing.T) {
			env := newReclaimEnv(t, true, handler)
			code, _ := env.add(t)
			if code != http.StatusConflict {
				t.Fatalf("status = %d, want 409", code)
			}
			if env.hits.Load() == 0 {
				t.Errorf("pds never asked")
			}
			env.assertHeld(t)
		})
	}
}

func TestAddEmailKeepsHeldAddressWhenPdsUnknown(t *testing.T) {
	t.Run("unreachable", func(t *testing.T) {
		env := newReclaimEnv(t, true, repoStatus("deleted", false))
		env.pds.Close()
		if code, _ := env.add(t); code != http.StatusConflict {
			t.Fatalf("status = %d, want 409", code)
		}
		env.assertHeld(t)
	})
	t.Run("did does not resolve", func(t *testing.T) {
		env := newReclaimEnvAt(t, true, "", &atomic.Int32{})
		env.d.Exec(`update emails set did = 'did:plc:unlisted' where did = ?`, ghostDid)
		if code, _ := env.add(t); code != http.StatusConflict {
			t.Fatalf("status = %d, want 409", code)
		}
		if got, _ := db.GetAllEmails(env.d, "did:plc:unlisted"); len(got) != 2 {
			t.Errorf("unlisted emails = %d, want 2 untouched", len(got))
		}
		env.kv.assertIdle(t)
	})
	t.Run("did document without a pds", func(t *testing.T) {
		env := newReclaimEnvAt(t, true, "", &atomic.Int32{})
		if code, _ := env.add(t); code != http.StatusConflict {
			t.Fatalf("status = %d, want 409", code)
		}
		env.assertHeld(t)
	})
	t.Run("no resolver or probe configured", func(t *testing.T) {
		router, d, rec, sign := newEmailXrpc(t)
		if err := db.AddEmail(d, models.Email{Did: ghostDid, Address: heldEmail, Verified: true, Primary: true}); err != nil {
			t.Fatalf("AddEmail: %v", err)
		}
		if code := postJSON(t, router, addNsid, `{"email":"`+heldEmail+`"}`, sign).Code; code != http.StatusConflict {
			t.Fatalf("status = %d, want 409", code)
		}
		rec.assertIdle(t)
	})
}

func TestAddEmailReclaimsFromDeletedAccount(t *testing.T) {
	cases := map[string]http.HandlerFunc{
		"status deleted":  repoStatus("deleted", false),
		"RepoNotFound":    xrpcFailure(400, "RepoNotFound"),
		"AccountNotFound": xrpcFailure(400, "AccountNotFound"),
	}
	for name, handler := range cases {
		t.Run(name, func(t *testing.T) {
			env := newReclaimEnv(t, true, handler)
			code, mail := env.add(t)
			if code != http.StatusOK {
				t.Fatalf("status = %d, want 200", code)
			}
			env.assertReclaimed(t, mail)
		})
	}
}

func TestAddEmailReclaimAsksTheCurrentPds(t *testing.T) {
	var got string
	env := newReclaimEnv(t, true, func(w http.ResponseWriter, r *http.Request) {
		got = r.URL.Path + "?" + r.URL.RawQuery
		repoStatus("deleted", false)(w, r)
	})
	if code, _ := env.add(t); code != http.StatusOK {
		t.Fatalf("status = %d, want 200", code)
	}
	if want := "/xrpc/com.atproto.sync.getRepoStatus?did=did%3Aplc%3Aghost"; got != want {
		t.Errorf("pds request = %q, want %q", got, want)
	}
}

func TestAddEmailReclaimedAddressResendsOnRepeat(t *testing.T) {
	env := newReclaimEnv(t, true, repoStatus("deleted", false))
	if code, _ := env.add(t); code != http.StatusOK {
		t.Fatalf("first status = %d, want 200", code)
	}
	hits := env.hits.Load()
	if code, _ := env.add(t); code != http.StatusOK {
		t.Fatalf("repeat status = %d, want 200", code)
	}
	if env.hits.Load() != hits {
		t.Errorf("repeat probed the pds again for an address the caller already holds")
	}
}

func TestAddEmailReclaimLosesRaceToAnotherClaimant(t *testing.T) {
	const winner = "did:plc:winner"
	var env *reclaimEnv
	env = newReclaimEnv(t, true, func(w http.ResponseWriter, r *http.Request) {
		// another request reclaims and claims the address while this one probes
		if _, err := db.DeleteAccountEmails(env.d, ghostDid); err != nil {
			t.Errorf("DeleteAccountEmails: %v", err)
		}
		if err := db.InsertUnverifiedEmail(env.d, winner, heldEmail, "tok"); err != nil {
			t.Errorf("InsertUnverifiedEmail: %v", err)
		}
		repoStatus("deleted", false)(w, r)
	})
	if code, _ := env.add(t); code != http.StatusConflict {
		t.Fatalf("status = %d, want 409", code)
	}
	if got, _ := db.GetAllEmails(env.d, winner); len(got) != 1 {
		t.Errorf("winner rows = %d, want 1 untouched", len(got))
	}
	if got, _ := db.GetAllEmails(env.d, testActor); len(got) != 0 {
		t.Errorf("loser gained rows %+v", got)
	}
}

func TestAddEmailNeverReclaimsViaNonPublicPds(t *testing.T) {
	for _, pds := range []string{
		"http://127.0.0.1:1",
		"http://[::1]:1",
		"http://10.0.0.5",
		"http://192.168.1.1",
		"http://169.254.169.254",
		"http://0.0.0.0",
		"file:///etc/passwd",
		"ftp://pds.example.com",
		"http://",
	} {
		t.Run(pds, func(t *testing.T) {
			env := newReclaimEnvAt(t, false, pds, &atomic.Int32{})
			if code, _ := env.add(t); code != http.StatusConflict {
				t.Fatalf("status = %d, want 409", code)
			}
			env.assertHeld(t)
		})
	}

	t.Run("hostname resolving to loopback", func(t *testing.T) {
		// the loopback server would answer "deleted", so a hit means the guard failed
		hits := &atomic.Int32{}
		pds := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
			hits.Add(1)
			repoStatus("deleted", false)(w, r)
		}))
		t.Cleanup(pds.Close)
		env := newReclaimEnvAt(t, false, strings.Replace(pds.URL, "127.0.0.1", "localhost", 1), hits)
		if code, _ := env.add(t); code != http.StatusConflict {
			t.Fatalf("status = %d, want 409", code)
		}
		if hits.Load() != 0 {
			t.Errorf("pds on loopback was contacted %d times", hits.Load())
		}
		env.assertHeld(t)
	})

	t.Run("redirect to loopback is not followed", func(t *testing.T) {
		hits := &atomic.Int32{}
		target := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
			hits.Add(1)
			repoStatus("deleted", false)(w, r)
		}))
		t.Cleanup(target.Close)
		env := newReclaimEnv(t, true, func(w http.ResponseWriter, r *http.Request) {
			http.Redirect(w, r, target.URL+r.URL.RequestURI(), http.StatusFound)
		})
		if code, _ := env.add(t); code != http.StatusConflict {
			t.Fatalf("status = %d, want 409", code)
		}
		if hits.Load() != 0 {
			t.Errorf("redirect target was contacted")
		}
		env.assertHeld(t)
	})
}
