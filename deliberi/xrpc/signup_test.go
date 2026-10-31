package xrpc

import (
	"database/sql"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"log/slog"
	"net/http"
	"net/http/httptest"
	"strings"
	"sync"
	"testing"
	"time"

	config "tangled.org/core/deliberi/config"
	db "tangled.org/core/deliberi/db"
	"tangled.org/core/deliberi/mailer"
	"tangled.org/core/deliberi/models"
)

const (
	testInviteCode = "invite-code-abc123"
	testNewDid     = "did:plc:newuser"
)

const testAdminSecret = "test-admin-secret"

// pdsRecorder stubs the PDS endpoints the signup handlers call and records them.
type pdsRecorder struct {
	mu             sync.Mutex
	inviteMints    int
	createAccount  []map[string]any
	adminDeletes   []string
	rejectCreate   string
	preauthorize   []map[string]string
	noPreauthorize bool
}

func (p *pdsRecorder) Preauthorizations() []map[string]string {
	p.mu.Lock()
	defer p.mu.Unlock()
	return append([]map[string]string(nil), p.preauthorize...)
}

func (p *pdsRecorder) InviteMints() int {
	p.mu.Lock()
	defer p.mu.Unlock()
	return p.inviteMints
}

func (p *pdsRecorder) CreateAccounts() []map[string]any {
	p.mu.Lock()
	defer p.mu.Unlock()
	return append([]map[string]any(nil), p.createAccount...)
}

func (p *pdsRecorder) AdminDeletes() []string {
	p.mu.Lock()
	defer p.mu.Unlock()
	return append([]string(nil), p.adminDeletes...)
}

func newPdsStub(t *testing.T, rec *pdsRecorder) *httptest.Server {
	t.Helper()
	mux := http.NewServeMux()
	mux.HandleFunc("/xrpc/com.atproto.server.createInviteCode", func(w http.ResponseWriter, r *http.Request) {
		user, pass, ok := r.BasicAuth()
		if !ok || user != "admin" || pass != testAdminSecret {
			w.WriteHeader(http.StatusUnauthorized)
			return
		}
		rec.mu.Lock()
		rec.inviteMints++
		rec.mu.Unlock()
		w.Header().Set("Content-Type", "application/json")
		fmt.Fprint(w, `{"code":"`+testInviteCode+`"}`)
	})
	mux.HandleFunc("/xrpc/com.atproto.server.createAccount", func(w http.ResponseWriter, r *http.Request) {
		var body map[string]any
		json.NewDecoder(r.Body).Decode(&body)
		rec.mu.Lock()
		rec.createAccount = append(rec.createAccount, body)
		reject := rec.rejectCreate
		rec.mu.Unlock()
		w.Header().Set("Content-Type", "application/json")
		if reject != "" {
			w.WriteHeader(http.StatusBadRequest)
			fmt.Fprint(w, `{"error":"`+reject+`","message":"rejected by pds"}`)
			return
		}
		fmt.Fprint(w, `{"did":"`+testNewDid+`"}`)
	})
	mux.HandleFunc("/xrpc/com.atproto.admin.deleteAccount", func(w http.ResponseWriter, r *http.Request) {
		user, pass, ok := r.BasicAuth()
		if !ok || user != "admin" || pass != testAdminSecret {
			w.WriteHeader(http.StatusUnauthorized)
			return
		}
		var body map[string]string
		json.NewDecoder(r.Body).Decode(&body)
		rec.mu.Lock()
		rec.adminDeletes = append(rec.adminDeletes, body["did"])
		rec.mu.Unlock()
		w.WriteHeader(http.StatusOK)
	})
	mux.HandleFunc(pdsPreauthorizePath, func(w http.ResponseWriter, r *http.Request) {
		rec.mu.Lock()
		missing := rec.noPreauthorize
		rec.mu.Unlock()
		if missing {
			http.NotFound(w, r)
			return
		}
		user, pass, ok := r.BasicAuth()
		if !ok || user != "admin" || pass != testAdminSecret {
			w.WriteHeader(http.StatusUnauthorized)
			return
		}
		var body map[string]string
		json.NewDecoder(r.Body).Decode(&body)
		rec.mu.Lock()
		rec.preauthorize = append(rec.preauthorize, body)
		rec.mu.Unlock()
		w.Header().Set("Content-Type", "application/json")
		fmt.Fprint(w, `{"code":"cod-123","state":"state-456","iss":"https://pds.example"}`)
	})
	srv := httptest.NewServer(mux)
	t.Cleanup(srv.Close)
	return srv
}

func newTurnstileStub(t *testing.T, success bool) *httptest.Server {
	t.Helper()
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if success {
			w.Header().Set("Content-Type", "application/json")
			fmt.Fprint(w, `{"success":true}`)
			return
		}
		w.Header().Set("Content-Type", "application/json")
		fmt.Fprint(w, `{"success":false,"error-codes":["invalid-input-response"]}`)
	}))
	t.Cleanup(srv.Close)
	return srv
}

func newTurnstileStatusStub(t *testing.T, status int) *httptest.Server {
	t.Helper()
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		w.WriteHeader(status)
		fmt.Fprint(w, `{"success":false,"error-codes":["internal-error"]}`)
	}))
	t.Cleanup(srv.Close)
	return srv
}

func newTurnstileSlowStub(t *testing.T) (*httptest.Server, func()) {
	t.Helper()
	release := make(chan struct{})
	var once sync.Once
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		select {
		case <-release:
		case <-time.After(2 * time.Second):
		}
	}))
	t.Cleanup(srv.Close)
	return srv, func() { once.Do(func() { close(release) }) }
}

func newSignupXrpc(t *testing.T, configure ...func(*Xrpc)) (http.Handler, *db.DB, *kvRecorder, *pdsRecorder) {
	t.Helper()
	rec := &kvRecorder{}
	pds := &pdsRecorder{}
	srv := newPdsStub(t, pds)
	turnstile := newTurnstileStub(t, true)
	_, router, d, _ := newTestXrpcFull(t, func(x *Xrpc) {
		x.Config.Pds.AdminSecret = testAdminSecret
		x.Config.Pds.Host = srv.URL
		x.Config.BaseURL = "https://tangled.example"
		x.Config.TurnstileSecretKey = "test-turnstile-secret"
		x.Config.TurnstileVerifyURL = turnstile.URL
		x.Sender = mailer.New(config.ResendConfig{}, slog.New(slog.NewTextHandler(io.Discard, nil)))
		x.KV = rec
		for _, c := range configure {
			c(x)
		}
	})
	return router, d, rec, pds
}

func withTurnstile(srv *httptest.Server) func(*Xrpc) {
	return func(x *Xrpc) { x.Config.TurnstileVerifyURL = srv.URL }
}

func TestAccountBeginSignupStoresTokenAndSendsLink(t *testing.T) {
	router, d, kvRec, _ := newSignupXrpc(t)

	emitted := captureStdout(t, func() {
		rec := postOpen(t, router, "org.tangled.temp.account.beginSignup", `{"email":" Alice@Example.com ","turnstileToken":"test"}`)
		if rec.Code != http.StatusOK {
			t.Fatalf("status = %d, want 200; body=%s", rec.Code, rec.Body.String())
		}
	})

	if !strings.Contains(emitted, "to:   alice@example.com") {
		t.Fatalf("email not addressed to canonical alice@example.com in:\n%s", emitted)
	}

	token := ""
	invite := ""
	rows, err := d.Query(`select verification_token, invite_code from signups_inflight where email = 'alice@example.com'`)
	if err != nil {
		t.Fatalf("query inflight: %v", err)
	}
	defer rows.Close()
	if rows.Next() {
		rows.Scan(&token, &invite)
	}
	if token == "" {
		t.Fatal("inflight row missing verification_token")
	}
	assertVerificationToken(t, token)
	if invite == "" {
		t.Fatal("inflight row missing invite_code")
	}

	if !strings.Contains(emitted, "/signup/verify?token="+token) {
		t.Fatalf("email link missing verification token; got:\n%s", emitted)
	}
	if strings.Contains(emitted, invite) {
		t.Fatalf("email leaked the invite code %q:\n%s", invite, emitted)
	}

	kvRec.assertIdle(t)
}

func TestAccountBeginSignupRejectsRegisteredEmail(t *testing.T) {
	router, d, kvRec, _ := newSignupXrpc(t)

	if err := db.AddEmail(d, models.Email{Did: testNewDid, Address: "alice@example.com", Verified: true, Primary: true}); err != nil {
		t.Fatalf("AddEmail: %v", err)
	}

	rec := postOpen(t, router, "org.tangled.temp.account.beginSignup", `{"email":"alice@example.com","turnstileToken":"test"}`)
	if rec.Code != http.StatusConflict {
		t.Fatalf("status = %d, want 409", rec.Code)
	}
	if !strings.Contains(rec.Body.String(), "EmailAlreadyRegistered") {
		t.Fatalf("error body = %s, want EmailAlreadyRegistered", rec.Body.String())
	}
	kvRec.assertIdle(t)
}

func TestAccountBeginSignupRejectsMissingTurnstile(t *testing.T) {
	router, d, kvRec, pds := newSignupXrpc(t)

	rec := postOpen(t, router, "org.tangled.temp.account.beginSignup", `{"email":"kate@example.com"}`)
	if rec.Code != http.StatusBadRequest {
		t.Fatalf("status = %d, want 400; body=%s", rec.Code, rec.Body.String())
	}
	if !strings.Contains(rec.Body.String(), "CaptchaFailed") {
		t.Fatalf("error body = %s, want CaptchaFailed", rec.Body.String())
	}
	if mints := pds.InviteMints(); mints != 0 {
		t.Fatalf("invite minted without a captcha (mints=%d)", mints)
	}
	if n := inflightCount(t, d, "kate@example.com"); n != 0 {
		t.Fatalf("inflight row created without a captcha (count=%d)", n)
	}
	kvRec.assertIdle(t)
}

func TestAccountBeginSignupRejectsInvalidTurnstile(t *testing.T) {
	router, d, kvRec, pds := newSignupXrpc(t, withTurnstile(newTurnstileStub(t, false)))

	rec := postOpen(t, router, "org.tangled.temp.account.beginSignup",
		`{"email":"kate@example.com","turnstileToken":"bogus"}`)
	if rec.Code != http.StatusBadRequest {
		t.Fatalf("status = %d, want 400; body=%s", rec.Code, rec.Body.String())
	}
	if !strings.Contains(rec.Body.String(), "CaptchaFailed") {
		t.Fatalf("error body = %s, want CaptchaFailed", rec.Body.String())
	}
	if mints := pds.InviteMints(); mints != 0 {
		t.Fatalf("invite minted for a rejected captcha (mints=%d)", mints)
	}
	if n := inflightCount(t, d, "kate@example.com"); n != 0 {
		t.Fatalf("inflight row created for a rejected captcha (count=%d)", n)
	}
	kvRec.assertIdle(t)
}

func TestAccountBeginSignupFailsClosedWithoutSecret(t *testing.T) {
	_, router, _, _ := newTestXrpcFull(t, func(x *Xrpc) {
		x.Config.Pds.AdminSecret = testAdminSecret
		x.Config.BaseURL = "https://tangled.example"
		x.Config.TurnstileVerifyURL = newTurnstileStub(t, true).URL
	})

	rec := postOpen(t, router, "org.tangled.temp.account.beginSignup",
		`{"email":"kate@example.com","turnstileToken":"test"}`)
	if rec.Code != http.StatusInternalServerError {
		t.Fatalf("status = %d, want 500; body=%s", rec.Code, rec.Body.String())
	}
}

func TestAccountBeginSignupUpstreamErrorIsInternal(t *testing.T) {
	router, d, kvRec, pds := newSignupXrpc(t, withTurnstile(newTurnstileStatusStub(t, http.StatusInternalServerError)))

	rec := postOpen(t, router, "org.tangled.temp.account.beginSignup",
		`{"email":"kate@example.com","turnstileToken":"test"}`)
	if rec.Code != http.StatusInternalServerError {
		t.Fatalf("status = %d, want 500; body=%s", rec.Code, rec.Body.String())
	}
	if mints := pds.InviteMints(); mints != 0 {
		t.Fatalf("invite minted despite upstream failure (mints=%d)", mints)
	}
	if n := inflightCount(t, d, "kate@example.com"); n != 0 {
		t.Fatalf("inflight row created despite upstream failure (count=%d)", n)
	}
	kvRec.assertIdle(t)
}

func TestAccountBeginSignupStalledSiteverifyDoesNotHang(t *testing.T) {
	slow, release := newTurnstileSlowStub(t)
	router, _, kvRec, _ := newSignupXrpc(t, withTurnstile(slow))
	defer release()

	old := turnstileClient
	turnstileClient = &http.Client{Timeout: 50 * time.Millisecond}
	t.Cleanup(func() { turnstileClient = old })

	start := time.Now()
	rec := postOpen(t, router, "org.tangled.temp.account.beginSignup",
		`{"email":"kate@example.com","turnstileToken":"test"}`)
	elapsed := time.Since(start)
	if rec.Code != http.StatusInternalServerError {
		t.Fatalf("status = %d, want 500; body=%s", rec.Code, rec.Body.String())
	}
	if elapsed > 2*time.Second {
		t.Fatalf("signup hung on a stalled siteverify: took %s", elapsed)
	}
	kvRec.assertIdle(t)
}

func TestAccountCompleteSignupWithToken(t *testing.T) {
	router, d, kvRec, pds := newSignupXrpc(t)

	token, err := generateVerificationToken()
	if err != nil {
		t.Fatalf("generate token: %v", err)
	}
	if err := db.AddInflightSignup(d, models.InflightSignup{Email: "bob@example.com", InviteCode: testInviteCode, VerificationToken: token}); err != nil {
		t.Fatalf("seed inflight: %v", err)
	}

	rec := postOpen(t, router, "org.tangled.temp.account.completeSignup",
		`{"token":"`+token+`","username":"bobby","password":"password1234"}`)
	if rec.Code != http.StatusOK {
		t.Fatalf("status = %d, want 200; body=%s", rec.Code, rec.Body.String())
	}
	var out tangledTempAccountCompleteSignupOutput
	if err := json.Unmarshal(rec.Body.Bytes(), &out); err != nil {
		t.Fatalf("decode: %v; body=%s", err, rec.Body.String())
	}
	if out.Did != testNewDid {
		t.Fatalf("did = %q, want %q", out.Did, testNewDid)
	}
	if out.Handle == "" || !strings.HasPrefix(out.Handle, "bobby.") {
		t.Fatalf("handle = %q, want bobby.<pds domain>", out.Handle)
	}

	accounts := pds.CreateAccounts()
	if len(accounts) != 1 {
		t.Fatalf("createAccount calls = %d, want 1", len(accounts))
	}
	body := accounts[0]
	if body["inviteCode"] != testInviteCode {
		t.Fatalf("createAccount inviteCode = %v, want %q", body["inviteCode"], testInviteCode)
	}
	if body["email"] != "bob@example.com" {
		t.Fatalf("createAccount email = %v, want bob@example.com", body["email"])
	}
	if body["handle"] != out.Handle {
		t.Fatalf("createAccount handle = %v, want %q", body["handle"], out.Handle)
	}

	row := emailByAddress(t, d, testNewDid, "bob@example.com")
	if !row.Verified || !row.Primary {
		t.Fatalf("email row = verified:%v primary:%v, want verified+primary", row.Verified, row.Primary)
	}

	emailDids, primaries, deletes := kvRec.snapshot()
	if len(emailDids) != 1 || emailDids[0] != "bob@example.com|"+testNewDid {
		t.Errorf("PutEmailDid calls = %v, want [bob@example.com|%s]", emailDids, testNewDid)
	}
	if len(primaries) != 1 || primaries[0] != testNewDid+"|bob@example.com" {
		t.Errorf("SetPrimaryEmail calls = %v, want [%s|bob@example.com]", primaries, testNewDid)
	}
	if len(deletes) != 0 {
		t.Errorf("unexpected KV deletes: %v", deletes)
	}

	// deletion runs in a goroutine; poll briefly
	deadline := time.Now().Add(2 * time.Second)
	for {
		_, err := db.GetInflightByToken(d, token)
		if errors.Is(err, sql.ErrNoRows) {
			break
		} else if err == nil && time.Now().After(deadline) {
			t.Fatal("inflight row still present after signup")
		} else if err != nil {
			t.Fatalf("GetInflightByToken: %v", err)
		}
		time.Sleep(10 * time.Millisecond)
	}
}

func TestAccountCompleteSignupBadToken(t *testing.T) {
	router, d, kvRec, _ := newSignupXrpc(t)

	token, _ := generateVerificationToken()
	if err := db.AddInflightSignup(d, models.InflightSignup{Email: "bob@example.com", InviteCode: testInviteCode, VerificationToken: token}); err != nil {
		t.Fatalf("seed inflight: %v", err)
	}

	rec := postOpen(t, router, "org.tangled.temp.account.completeSignup",
		`{"token":"deadbeefdeadbeefdeadbeefdeadbeefdeadbeefdeadbeefdeadbeefdeadbeef","username":"bobby","password":"password1234"}`)
	if rec.Code != http.StatusBadRequest {
		t.Fatalf("status = %d, want 400; body=%s", rec.Code, rec.Body.String())
	}
	if !strings.Contains(rec.Body.String(), "InvalidCode") {
		t.Fatalf("error body = %s, want InvalidCode", rec.Body.String())
	}

	if _, err := db.GetInflightByToken(d, token); err != nil {
		t.Fatalf("inflight row lost on bad token: %v", err)
	}
	kvRec.assertIdle(t)
}

func TestAccountCompleteSignupInvalidUsername(t *testing.T) {
	router, _, kvRec, _ := newSignupXrpc(t)

	rec := postOpen(t, router, "org.tangled.temp.account.completeSignup",
		`{"token":"`+strings.Repeat("ab", 32)+`","username":"UPPER","password":"password1234"}`)
	if rec.Code != http.StatusBadRequest {
		t.Fatalf("status = %d, want 400; body=%s", rec.Code, rec.Body.String())
	}
	if !strings.Contains(rec.Body.String(), "InvalidUsername") {
		t.Fatalf("error body = %s, want InvalidUsername", rec.Body.String())
	}
	kvRec.assertIdle(t)
}

func TestAccountCompleteSignupPdsRejection(t *testing.T) {
	for pdsTag, want := range map[string]string{
		"HandleNotAvailable": "UsernameNotAvailable",
		"InvalidHandle":      "InvalidUsername",
		"InvalidPassword":    "InvalidPassword",
	} {
		t.Run(pdsTag, func(t *testing.T) {
			router, d, kvRec, pds := newSignupXrpc(t)
			pds.rejectCreate = pdsTag

			token, _ := generateVerificationToken()
			if err := db.AddInflightSignup(d, models.InflightSignup{Email: "bob@example.com", InviteCode: testInviteCode, VerificationToken: token}); err != nil {
				t.Fatalf("seed inflight: %v", err)
			}

			rec := postOpen(t, router, "org.tangled.temp.account.completeSignup",
				`{"token":"`+token+`","username":"bobby","password":"password1234"}`)
			if rec.Code != http.StatusBadRequest {
				t.Fatalf("status = %d, want 400; body=%s", rec.Code, rec.Body.String())
			}
			if !strings.Contains(rec.Body.String(), `"`+want+`"`) {
				t.Fatalf("error body = %s, want %s", rec.Body.String(), want)
			}
			if _, err := db.GetInflightByToken(d, token); err != nil {
				t.Fatalf("inflight row lost on a rejected username: %v", err)
			}
			if deletes := pds.AdminDeletes(); len(deletes) != 0 {
				t.Fatalf("admin deletes = %v, want none", deletes)
			}
			kvRec.assertIdle(t)
		})
	}
}

func TestAccountCompleteSignupMissingToken(t *testing.T) {
	router, _, kvRec, _ := newSignupXrpc(t)

	rec := postOpen(t, router, "org.tangled.temp.account.completeSignup",
		`{"token":"  ","username":"bobby","password":"password1234"}`)
	if rec.Code != http.StatusBadRequest {
		t.Fatalf("status = %d, want 400; body=%s", rec.Code, rec.Body.String())
	}
	if !strings.Contains(rec.Body.String(), "InvalidCode") {
		t.Fatalf("error body = %s, want InvalidCode", rec.Body.String())
	}
	kvRec.assertIdle(t)
}

func inflightByEmail(t *testing.T, d *db.DB, email string) models.InflightSignup {
	t.Helper()
	row, err := db.GetInflightByEmail(d, email)
	if err != nil {
		t.Fatalf("GetInflightByEmail(%s): %v", email, err)
	}
	return row
}

func expireInflight(t *testing.T, d *db.DB, email string) {
	t.Helper()
	if _, err := d.Exec(`update signups_inflight set expires_at = '2000-01-01T00:00:00Z' where email = ?`, email); err != nil {
		t.Fatalf("expire inflight: %v", err)
	}
}

func backdateInflightSent(t *testing.T, d *db.DB, email string) {
	t.Helper()
	if _, err := d.Exec(`update signups_inflight set last_sent = strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '-2 minutes') where email = ?`, email); err != nil {
		t.Fatalf("backdate last_sent: %v", err)
	}
}

func inflightCount(t *testing.T, d *db.DB, email string) int {
	t.Helper()
	var n int
	if err := d.QueryRow(`select count(*) from signups_inflight where email = ?`, email).Scan(&n); err != nil {
		t.Fatalf("count inflight: %v", err)
	}
	return n
}

func TestAccountResendSignupResendsSameLink(t *testing.T) {
	router, d, kvRec, pds := newSignupXrpc(t)

	rec := postOpen(t, router, "org.tangled.temp.account.beginSignup", `{"email":"Erin@Example.com","turnstileToken":"test"}`)
	if rec.Code != http.StatusOK {
		t.Fatalf("begin status = %d, want 200; body=%s", rec.Code, rec.Body.String())
	}
	if mints := pds.InviteMints(); mints != 1 {
		t.Fatalf("invite mints after begin = %d, want 1", mints)
	}
	row := inflightByEmail(t, d, "erin@example.com")
	backdateInflightSent(t, d, "erin@example.com")

	emitted := captureStdout(t, func() {
		res := postOpen(t, router, "org.tangled.temp.account.resendSignup", `{"email":"erin@example.com"}`)
		if res.Code != http.StatusOK {
			t.Fatalf("resend status = %d, want 200; body=%s", res.Code, res.Body.String())
		}
	})

	if !strings.Contains(emitted, "to:   erin@example.com") {
		t.Fatalf("resend not addressed to erin@example.com in:\n%s", emitted)
	}
	if !strings.Contains(emitted, "/signup/verify?token="+row.VerificationToken) {
		t.Fatalf("resend link differs from the stored token in:\n%s", emitted)
	}
	if mints := pds.InviteMints(); mints != 1 {
		t.Fatalf("invite mints after resend = %d, want still 1 (no new code)", mints)
	}
	if after := inflightByEmail(t, d, "erin@example.com"); after.VerificationToken != row.VerificationToken {
		t.Fatalf("resend rotated the token: %q -> %q", row.VerificationToken, after.VerificationToken)
	}
	kvRec.assertIdle(t)
}

func TestAccountResendSignupNoPending(t *testing.T) {
	router, _, kvRec, _ := newSignupXrpc(t)

	rec := postOpen(t, router, "org.tangled.temp.account.resendSignup", `{"email":"nobody@example.com"}`)
	if rec.Code != http.StatusNotFound {
		t.Fatalf("status = %d, want 404; body=%s", rec.Code, rec.Body.String())
	}
	if !strings.Contains(rec.Body.String(), "NoPendingSignup") {
		t.Fatalf("error body = %s, want NoPendingSignup", rec.Body.String())
	}
	kvRec.assertIdle(t)
}

func TestAccountResendSignupExpiredSweeps(t *testing.T) {
	router, d, kvRec, _ := newSignupXrpc(t)

	token, _ := generateVerificationToken()
	if err := db.AddInflightSignup(d, models.InflightSignup{Email: "erin@example.com", InviteCode: testInviteCode, VerificationToken: token}); err != nil {
		t.Fatalf("seed inflight: %v", err)
	}
	expireInflight(t, d, "erin@example.com")

	rec := postOpen(t, router, "org.tangled.temp.account.resendSignup", `{"email":"erin@example.com"}`)
	if rec.Code != http.StatusNotFound {
		t.Fatalf("status = %d, want 404; body=%s", rec.Code, rec.Body.String())
	}
	if !strings.Contains(rec.Body.String(), "NoPendingSignup") {
		t.Fatalf("error body = %s, want NoPendingSignup", rec.Body.String())
	}
	if n := inflightCount(t, d, "erin@example.com"); n != 0 {
		t.Fatalf("expired row still present after resend miss (count=%d)", n)
	}
	kvRec.assertIdle(t)
}

func TestAccountCompleteSignupExpiredToken(t *testing.T) {
	router, d, kvRec, pds := newSignupXrpc(t)

	token, _ := generateVerificationToken()
	if err := db.AddInflightSignup(d, models.InflightSignup{Email: "erin@example.com", InviteCode: testInviteCode, VerificationToken: token}); err != nil {
		t.Fatalf("seed inflight: %v", err)
	}
	expireInflight(t, d, "erin@example.com")

	rec := postOpen(t, router, "org.tangled.temp.account.completeSignup",
		`{"token":"`+token+`","username":"erin","password":"password1234"}`)
	if rec.Code != http.StatusBadRequest {
		t.Fatalf("status = %d, want 400; body=%s", rec.Code, rec.Body.String())
	}
	if !strings.Contains(rec.Body.String(), "InvalidCode") {
		t.Fatalf("error body = %s, want InvalidCode", rec.Body.String())
	}
	if n := inflightCount(t, d, "erin@example.com"); n != 0 {
		t.Fatalf("expired row still present after completeSignup miss (count=%d)", n)
	}
	if accounts := pds.CreateAccounts(); len(accounts) != 0 {
		t.Fatalf("createAccount called with an expired token: %v", accounts)
	}
	kvRec.assertIdle(t)
}

func TestAccountBeginSignupNormalizesTrailingSlashBaseURL(t *testing.T) {
	router, _, kvRec, _ := newSignupXrpc(t, func(x *Xrpc) { x.Config.BaseURL = "https://tangled.example/" })

	emitted := captureStdout(t, func() {
		rec := postOpen(t, router, "org.tangled.temp.account.beginSignup", `{"email":"gina-signup@example.com","turnstileToken":"test"}`)
		if rec.Code != http.StatusOK {
			t.Fatalf("status = %d, want 200; body=%s", rec.Code, rec.Body.String())
		}
	})

	if strings.Contains(emitted, "//signup/verify") {
		t.Fatalf("emailed link contains a double slash:\n%s", emitted)
	}
	if !strings.Contains(emitted, "https://tangled.example/signup/verify?token=") {
		t.Fatalf("emailed link missing normalized base in:\n%s", emitted)
	}
	kvRec.assertIdle(t)
}

func TestAccountBeginSignupCooldown(t *testing.T) {
	router, _, kvRec, _ := newSignupXrpc(t)

	first := postOpen(t, router, "org.tangled.temp.account.beginSignup", `{"email":"henry-signup@example.com","turnstileToken":"test"}`)
	if first.Code != http.StatusOK {
		t.Fatalf("first begin status = %d, want 200; body=%s", first.Code, first.Body.String())
	}

	second := postOpen(t, router, "org.tangled.temp.account.beginSignup", `{"email":"henry-signup@example.com","turnstileToken":"test"}`)
	if second.Code != http.StatusTooManyRequests {
		t.Fatalf("immediate re-begin status = %d, want 429; body=%s", second.Code, second.Body.String())
	}
	if !strings.Contains(second.Body.String(), "TooManyRequests") {
		t.Fatalf("error body = %s, want TooManyRequests", second.Body.String())
	}
	kvRec.assertIdle(t)
}

func TestAccountResendSignupCooldown(t *testing.T) {
	router, d, kvRec, _ := newSignupXrpc(t)

	token, _ := generateVerificationToken()
	if err := db.AddInflightSignup(d, models.InflightSignup{Email: "ivan-signup@example.com", InviteCode: testInviteCode, VerificationToken: token}); err != nil {
		t.Fatalf("seed inflight: %v", err)
	}
	backdateInflightSent(t, d, "ivan-signup@example.com")

	first := postOpen(t, router, "org.tangled.temp.account.resendSignup", `{"email":"ivan-signup@example.com"}`)
	if first.Code != http.StatusOK {
		t.Fatalf("first resend status = %d, want 200; body=%s", first.Code, first.Body.String())
	}

	second := postOpen(t, router, "org.tangled.temp.account.resendSignup", `{"email":"ivan-signup@example.com"}`)
	if second.Code != http.StatusTooManyRequests {
		t.Fatalf("immediate re-resend status = %d, want 429; body=%s", second.Code, second.Body.String())
	}
	kvRec.assertIdle(t)
}

func TestAccountCompleteSignupRollsBackOnAddEmailConflict(t *testing.T) {
	router, d, kvRec, pds := newSignupXrpc(t)

	if err := db.AddEmail(d, models.Email{Did: "did:plc:other", Address: "judy@example.com", Verified: true, Primary: true}); err != nil {
		t.Fatalf("seed competing email: %v", err)
	}
	token, _ := generateVerificationToken()
	if err := db.AddInflightSignup(d, models.InflightSignup{Email: "judy@example.com", InviteCode: testInviteCode, VerificationToken: token}); err != nil {
		t.Fatalf("seed inflight: %v", err)
	}

	rec := postOpen(t, router, "org.tangled.temp.account.completeSignup",
		`{"token":"`+token+`","username":"judy","password":"password1234"}`)
	if rec.Code != http.StatusConflict {
		t.Fatalf("status = %d, want 409; body=%s", rec.Code, rec.Body.String())
	}
	if !strings.Contains(rec.Body.String(), "EmailAlreadyRegistered") {
		t.Fatalf("error body = %s, want EmailAlreadyRegistered", rec.Body.String())
	}

	deletes := pds.AdminDeletes()
	if len(deletes) != 1 || deletes[0] != testNewDid {
		t.Fatalf("admin.deleteAccount calls = %v, want [%s]", deletes, testNewDid)
	}
	emails, err := db.GetAllEmails(d, testNewDid)
	if err != nil {
		t.Fatalf("GetAllEmails: %v", err)
	}
	if len(emails) != 0 {
		t.Fatalf("email row leaked for rolled-back account: %v", emails)
	}
	if _, err := db.GetInflightByToken(d, token); err != nil {
		t.Fatalf("inflight row lost on conflict: %v", err)
	}
	kvRec.assertIdle(t)
}

// typed mirror of the generated output so the assertions don't depend on codegen
type tangledTempAccountCompleteSignupOutput struct {
	Did           string `json:"did"`
	Handle        string `json:"handle"`
	Authorization *struct {
		Code  string `json:"code"`
		State string `json:"state"`
		Iss   string `json:"iss"`
	} `json:"authorization"`
}

func completeSignupWithRequest(t *testing.T, requestUri string, configure func(*pdsRecorder)) (tangledTempAccountCompleteSignupOutput, *pdsRecorder) {
	t.Helper()
	router, d, _, pds := newSignupXrpc(t)
	if configure != nil {
		configure(pds)
	}
	token, _ := generateVerificationToken()
	if err := db.AddInflightSignup(d, models.InflightSignup{Email: "lena@example.com", InviteCode: testInviteCode, VerificationToken: token}); err != nil {
		t.Fatalf("seed inflight: %v", err)
	}
	body := map[string]string{"token": token, "username": "lenaa", "password": "password1234"}
	if requestUri != "" {
		body["requestUri"] = requestUri
	}
	raw, _ := json.Marshal(body)
	rec := postOpen(t, router, "org.tangled.temp.account.completeSignup", string(raw))
	if rec.Code != http.StatusOK {
		t.Fatalf("status = %d, want 200; body=%s", rec.Code, rec.Body.String())
	}
	var out tangledTempAccountCompleteSignupOutput
	if err := json.Unmarshal(rec.Body.Bytes(), &out); err != nil {
		t.Fatalf("decode: %v; body=%s", err, rec.Body.String())
	}
	if out.Did != testNewDid {
		t.Fatalf("did = %q, want %q", out.Did, testNewDid)
	}
	if deletes := pds.AdminDeletes(); len(deletes) != 0 {
		t.Fatalf("admin deletes = %v, want the account kept", deletes)
	}
	return out, pds
}

func TestAccountCompleteSignupAuthorizesTheBrowsersRequest(t *testing.T) {
	const requestUri = "urn:ietf:params:oauth:request_uri:req-abc"
	out, pds := completeSignupWithRequest(t, requestUri, nil)

	calls := pds.Preauthorizations()
	if len(calls) != 1 || calls[0]["did"] != testNewDid || calls[0]["requestUri"] != requestUri {
		t.Fatalf("preauthorize calls = %v, want one for %s with %s", calls, testNewDid, requestUri)
	}
	if out.Authorization == nil {
		t.Fatal("authorization missing from the output")
	}
	if out.Authorization.Code != "cod-123" || out.Authorization.State != "state-456" || out.Authorization.Iss != "https://pds.example" {
		t.Fatalf("authorization = %+v, want the pds's code, state and iss", *out.Authorization)
	}
}

func TestAccountCompleteSignupWithoutRequestSkipsThePds(t *testing.T) {
	out, pds := completeSignupWithRequest(t, "", nil)
	if calls := pds.Preauthorizations(); len(calls) != 0 {
		t.Fatalf("preauthorize calls = %v, want none", calls)
	}
	if out.Authorization != nil {
		t.Fatalf("authorization = %+v, want none", *out.Authorization)
	}
}

func TestAccountCompleteSignupOnAStockPdsStillCreatesTheAccount(t *testing.T) {
	out, _ := completeSignupWithRequest(t, "urn:ietf:params:oauth:request_uri:req-abc", func(p *pdsRecorder) {
		p.noPreauthorize = true
	})
	if out.Authorization != nil {
		t.Fatalf("authorization = %+v, want none from a pds without the route", *out.Authorization)
	}
}

func getSignup(t *testing.T, router http.Handler, token string) *httptest.ResponseRecorder {
	t.Helper()
	rec := httptest.NewRecorder()
	router.ServeHTTP(rec, httptest.NewRequest(http.MethodGet, "/org.tangled.temp.account.getSignup?token="+token, nil))
	return rec
}

func TestAccountGetSignupReturnsEmail(t *testing.T) {
	var pdsHost string
	router, d, kvRec, _ := newSignupXrpc(t, func(x *Xrpc) { pdsHost = x.Config.Pds.Host })

	token, _ := generateVerificationToken()
	if err := db.AddInflightSignup(d, models.InflightSignup{Email: "fay@example.com", InviteCode: testInviteCode, VerificationToken: token}); err != nil {
		t.Fatalf("seed inflight: %v", err)
	}

	rec := getSignup(t, router, token)
	if rec.Code != http.StatusOK {
		t.Fatalf("status = %d, want 200; body=%s", rec.Code, rec.Body.String())
	}
	var out struct {
		Email string `json:"email"`
		Pds   string `json:"pds"`
	}
	if err := json.Unmarshal(rec.Body.Bytes(), &out); err != nil {
		t.Fatalf("decode: %v; body=%s", err, rec.Body.String())
	}
	if out.Email != "fay@example.com" {
		t.Fatalf("email = %q, want fay@example.com", out.Email)
	}
	if out.Pds != pdsHost {
		t.Fatalf("pds = %q, want %q", out.Pds, pdsHost)
	}
	if _, err := db.GetInflightByToken(d, token); err != nil {
		t.Fatalf("lookup consumed the inflight row: %v", err)
	}
	kvRec.assertIdle(t)
}

func TestAccountGetSignupDeadLink(t *testing.T) {
	router, d, _, _ := newSignupXrpc(t)

	expired, _ := generateVerificationToken()
	if err := db.AddInflightSignup(d, models.InflightSignup{Email: "gus@example.com", InviteCode: testInviteCode, VerificationToken: expired}); err != nil {
		t.Fatalf("seed inflight: %v", err)
	}
	expireInflight(t, d, "gus@example.com")

	for name, token := range map[string]string{"unknown": strings.Repeat("ab", 32), "expired": expired, "empty": ""} {
		t.Run(name, func(t *testing.T) {
			rec := getSignup(t, router, token)
			if rec.Code != http.StatusBadRequest {
				t.Fatalf("status = %d, want 400; body=%s", rec.Code, rec.Body.String())
			}
			if !strings.Contains(rec.Body.String(), "InvalidCode") {
				t.Fatalf("error body = %s, want InvalidCode", rec.Body.String())
			}
		})
	}
}

func TestSignupLinkEmailStatesExpiry(t *testing.T) {
	text, html := signupLinkEmail("https://tangled.example/signup/verify?token=abc", "https://assets.example")
	for name, body := range map[string]string{"text": text, "html": html} {
		if !strings.Contains(body, "expires in 24 hours") {
			t.Errorf("%s body does not state the link expiry: %s", name, body)
		}
		if !strings.Contains(body, "https://tangled.example/signup/verify?token=abc") {
			t.Errorf("%s body lost the link: %s", name, body)
		}
	}
}
