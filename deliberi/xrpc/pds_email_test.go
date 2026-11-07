package xrpc

import (
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"sync"
	"testing"
	"time"

	db "tangled.org/core/deliberi/db"
	"tangled.org/core/deliberi/models"
)

type pdsEmails struct {
	mu         sync.Mutex
	emails     map[string]string
	updates    []string
	failUpdate bool
	hang       bool
}

func (p *pdsEmails) email(did string) string {
	p.mu.Lock()
	defer p.mu.Unlock()
	return p.emails[did]
}

func (p *pdsEmails) updateLog() []string {
	p.mu.Lock()
	defer p.mu.Unlock()
	return append([]string(nil), p.updates...)
}

func newPdsEmailStub(t *testing.T, p *pdsEmails) *httptest.Server {
	t.Helper()
	mux := http.NewServeMux()
	authed := func(r *http.Request) bool {
		user, pass, ok := r.BasicAuth()
		return ok && user == "admin" && pass == testAdminSecret
	}
	mux.HandleFunc("/xrpc/com.atproto.admin.getAccountInfo", func(w http.ResponseWriter, r *http.Request) {
		if !authed(r) {
			w.WriteHeader(http.StatusUnauthorized)
			return
		}
		if p.hang {
			<-r.Context().Done()
			return
		}
		p.mu.Lock()
		email, ok := p.emails[r.URL.Query().Get("did")]
		p.mu.Unlock()
		if !ok {
			w.WriteHeader(http.StatusBadRequest)
			w.Write([]byte(`{"error":"InvalidRequest","message":"Account not found"}`))
			return
		}
		json.NewEncoder(w).Encode(map[string]string{"email": email})
	})
	mux.HandleFunc("/xrpc/com.atproto.admin.updateAccountEmail", func(w http.ResponseWriter, r *http.Request) {
		if !authed(r) {
			w.WriteHeader(http.StatusUnauthorized)
			return
		}
		var body map[string]string
		json.NewDecoder(r.Body).Decode(&body)
		p.mu.Lock()
		defer p.mu.Unlock()
		if p.failUpdate {
			w.WriteHeader(http.StatusInternalServerError)
			return
		}
		p.emails[body["account"]] = body["email"]
		p.updates = append(p.updates, body["account"]+"|"+body["email"])
	})
	srv := httptest.NewServer(mux)
	t.Cleanup(srv.Close)
	return srv
}

func newPdsEmailXrpc(t *testing.T, p *pdsEmails) (http.Handler, *db.DB, *kvRecorder, func(nsid string) string) {
	t.Helper()
	srv := newPdsEmailStub(t, p)
	rec := &kvRecorder{}
	_, router, d, sign := newTestXrpcFull(t, func(x *Xrpc) {
		x.Config.Pds.AdminSecret = testAdminSecret
		x.Config.Pds.Host = srv.URL
		x.KV = rec
	})
	return router, d, rec, sign
}

func seedPrimaryAndSecondary(t *testing.T, d *db.DB, primary, secondary string) {
	t.Helper()
	if err := db.AddEmail(d, models.Email{Did: testActor, Address: primary, Verified: true, Primary: true}); err != nil {
		t.Fatalf("AddEmail: %v", err)
	}
	seedVerifiedSecondary(t, d, testActor, secondary)
}

func assertPrimary(t *testing.T, d *db.DB, want, notWant string) {
	t.Helper()
	if !emailByAddress(t, d, testActor, want).Primary {
		t.Errorf("%s is not primary", want)
	}
	if emailByAddress(t, d, testActor, notWant).Primary {
		t.Errorf("%s is primary", notWant)
	}
}

const setPrimaryNsid = "org.tangled.temp.account.setPrimaryEmail"

func TestAccountSetPrimaryEmailUpdatesPdsEmail(t *testing.T) {
	p := &pdsEmails{emails: map[string]string{testActor: "old@example.com"}}
	router, d, _, sign := newPdsEmailXrpc(t, p)
	seedPrimaryAndSecondary(t, d, "old@example.com", "new@example.com")

	rec := postJSON(t, router, setPrimaryNsid, `{"email":"new@example.com"}`, sign)
	if rec.Code != http.StatusOK {
		t.Fatalf("status = %d, want 200; body=%s", rec.Code, rec.Body.String())
	}
	if got := p.email(testActor); got != "new@example.com" {
		t.Errorf("pds email = %q, want new@example.com", got)
	}
	assertPrimary(t, d, "new@example.com", "old@example.com")
}

func TestAccountSetPrimaryEmailPdsFailureChangesNothing(t *testing.T) {
	p := &pdsEmails{emails: map[string]string{testActor: "old@example.com"}, failUpdate: true}
	router, d, kvRec, sign := newPdsEmailXrpc(t, p)
	seedPrimaryAndSecondary(t, d, "old@example.com", "new@example.com")

	rec := postJSON(t, router, setPrimaryNsid, `{"email":"new@example.com"}`, sign)
	if rec.Code != http.StatusBadGateway {
		t.Fatalf("status = %d, want 502; body=%s", rec.Code, rec.Body.String())
	}
	assertPrimary(t, d, "old@example.com", "new@example.com")
	kvRec.assertIdle(t)
	if got := p.email(testActor); got != "old@example.com" {
		t.Errorf("pds email = %q, want old@example.com", got)
	}
}

func TestAccountSetPrimaryEmailGivesUpOnAHungPds(t *testing.T) {
	prev := pdsClient.Timeout
	pdsClient.Timeout = 50 * time.Millisecond
	t.Cleanup(func() { pdsClient.Timeout = prev })
	p := &pdsEmails{emails: map[string]string{testActor: "old@example.com"}, hang: true}
	router, d, kvRec, sign := newPdsEmailXrpc(t, p)
	seedPrimaryAndSecondary(t, d, "old@example.com", "new@example.com")

	rec := postJSON(t, router, setPrimaryNsid, `{"email":"new@example.com"}`, sign)
	if rec.Code != http.StatusBadGateway {
		t.Fatalf("status = %d, want 502; body=%s", rec.Code, rec.Body.String())
	}
	assertPrimary(t, d, "old@example.com", "new@example.com")
	kvRec.assertIdle(t)
}

func TestAccountSetPrimaryEmailSkipsAccountsOffThisPds(t *testing.T) {
	p := &pdsEmails{emails: map[string]string{"did:plc:someoneelse": "other@example.com"}}
	router, d, _, sign := newPdsEmailXrpc(t, p)
	seedPrimaryAndSecondary(t, d, "old@example.com", "new@example.com")

	rec := postJSON(t, router, setPrimaryNsid, `{"email":"new@example.com"}`, sign)
	if rec.Code != http.StatusOK {
		t.Fatalf("status = %d, want 200; body=%s", rec.Code, rec.Body.String())
	}
	if got := p.updateLog(); len(got) != 0 {
		t.Errorf("pds updates = %v, want none", got)
	}
	assertPrimary(t, d, "new@example.com", "old@example.com")
}

func TestAccountSetPrimaryEmailSkipsUpdateWhenPdsAlreadyMatches(t *testing.T) {
	p := &pdsEmails{emails: map[string]string{testActor: "New@Example.com"}}
	router, d, _, sign := newPdsEmailXrpc(t, p)
	seedPrimaryAndSecondary(t, d, "old@example.com", "new@example.com")

	rec := postJSON(t, router, setPrimaryNsid, `{"email":"new@example.com"}`, sign)
	if rec.Code != http.StatusOK {
		t.Fatalf("status = %d, want 200; body=%s", rec.Code, rec.Body.String())
	}
	if got := p.updateLog(); len(got) != 0 {
		t.Errorf("pds updates = %v, want none", got)
	}
}

func TestAccountSetPrimaryEmailRevertsPdsWhenDbWriteFails(t *testing.T) {
	p := &pdsEmails{emails: map[string]string{testActor: "drifted@example.com"}}
	router, d, kvRec, sign := newPdsEmailXrpc(t, p)
	seedPrimaryAndSecondary(t, d, "old@example.com", "new@example.com")
	if _, err := d.Exec(`create trigger refuse_primary before update of is_primary on emails
		begin select raise(abort, 'refused'); end`); err != nil {
		t.Fatalf("create trigger: %v", err)
	}

	rec := postJSON(t, router, setPrimaryNsid, `{"email":"new@example.com"}`, sign)
	if rec.Code != http.StatusInternalServerError {
		t.Fatalf("status = %d, want 500; body=%s", rec.Code, rec.Body.String())
	}
	if got := p.email(testActor); got != "drifted@example.com" {
		t.Errorf("pds email = %q, want the value read before the change", got)
	}
	if got := p.updateLog(); len(got) != 2 {
		t.Errorf("pds updates = %v, want the change and its revert", got)
	}
	kvRec.assertIdle(t)
}

func TestAccountVerifyEmailFirstPrimaryUpdatesPdsEmail(t *testing.T) {
	p := &pdsEmails{emails: map[string]string{testActor: "old@example.com"}}
	router, d, _, _ := newPdsEmailXrpc(t, p)
	if err := db.InsertUnverifiedEmail(d, testActor, "bob@example.com", verifTokenA); err != nil {
		t.Fatalf("InsertUnverifiedEmail: %v", err)
	}

	rec := postOpen(t, router, "org.tangled.temp.account.verifyEmail", `{"token":"`+verifTokenA+`"}`)
	if rec.Code != http.StatusOK {
		t.Fatalf("status = %d, want 200; body=%s", rec.Code, rec.Body.String())
	}
	if got := p.email(testActor); got != "bob@example.com" {
		t.Errorf("pds email = %q, want bob@example.com", got)
	}
}

func TestAccountVerifyEmailPdsFailureKeepsTokenUnspent(t *testing.T) {
	p := &pdsEmails{emails: map[string]string{testActor: "old@example.com"}, failUpdate: true}
	router, d, kvRec, _ := newPdsEmailXrpc(t, p)
	if err := db.InsertUnverifiedEmail(d, testActor, "bob@example.com", verifTokenA); err != nil {
		t.Fatalf("InsertUnverifiedEmail: %v", err)
	}

	rec := postOpen(t, router, "org.tangled.temp.account.verifyEmail", `{"token":"`+verifTokenA+`"}`)
	if rec.Code != http.StatusBadGateway {
		t.Fatalf("status = %d, want 502; body=%s", rec.Code, rec.Body.String())
	}
	row := emailByAddress(t, d, testActor, "bob@example.com")
	if row.Verified || row.Primary || row.VerificationCode != verifTokenA {
		t.Errorf("failed verify changed the row: %+v", row)
	}
	kvRec.assertIdle(t)
}
