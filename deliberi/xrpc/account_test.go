package xrpc

import (
	"encoding/json"
	"io"
	"log/slog"
	"net/http"
	"net/http/httptest"
	"os"
	"sort"
	"strings"
	"sync"
	"testing"

	tangled "tangled.org/core/api/org_tangled"
	config "tangled.org/core/deliberi/config"
	db "tangled.org/core/deliberi/db"
	"tangled.org/core/deliberi/kv"
	"tangled.org/core/deliberi/mailer"
	"tangled.org/core/deliberi/models"
)

type kvRecorder struct {
	mu        sync.Mutex
	emailDids []string
	primaries []string
	deletes   []string
}

func (k *kvRecorder) PutEmailDid(email, did string) {
	k.mu.Lock()
	defer k.mu.Unlock()
	k.emailDids = append(k.emailDids, email+"|"+did)
}

func (k *kvRecorder) SetPrimaryEmail(did, email string) {
	k.mu.Lock()
	defer k.mu.Unlock()
	k.primaries = append(k.primaries, did+"|"+email)
}

func (k *kvRecorder) DeleteEmailKey(email string) {
	k.mu.Lock()
	defer k.mu.Unlock()
	k.deletes = append(k.deletes, email)
}

func (k *kvRecorder) DeletePrimaryEmail(did string) {
	k.mu.Lock()
	defer k.mu.Unlock()
	k.deletes = append(k.deletes, "__primary:"+did)
}

func (k *kvRecorder) snapshot() (emailDids, primaries, deletes []string) {
	k.mu.Lock()
	defer k.mu.Unlock()
	return append([]string(nil), k.emailDids...), append([]string(nil), k.primaries...), append([]string(nil), k.deletes...)
}

func (k *kvRecorder) assertIdle(t *testing.T) {
	t.Helper()
	emailDids, primaries, deletes := k.snapshot()
	if len(emailDids) != 0 || len(primaries) != 0 || len(deletes) != 0 {
		t.Errorf("unexpected KV writes: puts=%v primaries=%v deletes=%v", emailDids, primaries, deletes)
	}
}

var _ kv.EmailKV = (*kvRecorder)(nil)

func newEmailXrpc(t *testing.T) (http.Handler, *db.DB, *kvRecorder, func(nsid string) string) {
	t.Helper()
	rec := &kvRecorder{}
	x, router, d, sign := newTestXrpcFull(t, func(x *Xrpc) {
		x.Sender = mailer.New(config.ResendConfig{}, slog.New(slog.NewTextHandler(io.Discard, nil)))
		x.KV = rec
	})
	_ = x
	return router, d, rec, sign
}

func postJSON(t *testing.T, router http.Handler, nsid, body string, sign func(nsid string) string) *httptest.ResponseRecorder {
	t.Helper()
	req := httptest.NewRequest(http.MethodPost, "/"+nsid, strings.NewReader(body))
	req.Header.Set("Authorization", "Bearer "+sign(nsid))
	rec := httptest.NewRecorder()
	router.ServeHTTP(rec, req)
	return rec
}

func postOpen(t *testing.T, router http.Handler, nsid, body string) *httptest.ResponseRecorder {
	t.Helper()
	req := httptest.NewRequest(http.MethodPost, "/"+nsid, strings.NewReader(body))
	rec := httptest.NewRecorder()
	router.ServeHTTP(rec, req)
	return rec
}

func emailByAddress(t *testing.T, d *db.DB, did, addr string) models.Email {
	t.Helper()
	emails, err := db.GetAllEmails(d, did)
	if err != nil {
		t.Fatalf("GetAllEmails: %v", err)
	}
	for _, e := range emails {
		if e.Address == addr {
			return e
		}
	}
	t.Fatalf("no email row for %s on %s", addr, did)
	return models.Email{}
}

func assertVerificationToken(t *testing.T, token string) {
	t.Helper()
	if len(token) != 64 {
		t.Errorf("token %q not 64 hex characters", token)
	}
	for _, c := range token {
		if !(c >= '0' && c <= '9' || c >= 'a' && c <= 'f') {
			t.Errorf("token %q contains non-hex character", token)
		}
	}
}

func captureStdout(t *testing.T, fn func()) string {
	t.Helper()
	old := os.Stdout
	r, w, err := os.Pipe()
	if err != nil {
		t.Fatalf("pipe: %v", err)
	}
	os.Stdout = w
	defer func() { os.Stdout = old }()
	fn()
	w.Close()
	data, err := io.ReadAll(r)
	if err != nil {
		t.Fatalf("read stdout: %v", err)
	}
	return string(data)
}

func seedVerifiedSecondary(t *testing.T, d *db.DB, did, addr string) {
	t.Helper()
	if err := db.InsertUnverifiedEmail(d, did, addr, "000000"); err != nil {
		t.Fatalf("InsertUnverifiedEmail: %v", err)
	}
	if err := db.MarkEmailVerified(d, did, addr); err != nil {
		t.Fatalf("MarkEmailVerified: %v", err)
	}
}

func TestAccountAddEmailCanonicalizesAndInsertsUnverified(t *testing.T) {
	router, d, kvRec, sign := newEmailXrpc(t)

	emitted := captureStdout(t, func() {
		rec := postJSON(t, router, "org.tangled.temp.account.addEmail", `{"email":" Alice@Example.com "}`, sign)
		if rec.Code != http.StatusOK {
			t.Fatalf("status = %d, want 200; body=%s", rec.Code, rec.Body.String())
		}
	})

	row := emailByAddress(t, d, testActor, "alice@example.com")
	if row.Verified {
		t.Errorf("email verified before link submission")
	}
	if row.Primary {
		t.Errorf("unverified email marked primary")
	}
	assertVerificationToken(t, row.VerificationCode)
	if !strings.Contains(emitted, "alice@example.com") ||
		!strings.Contains(emitted, "/verify/email?token="+row.VerificationCode) {
		t.Errorf("verification email missing canonical address or link; emitted:\n%s", emitted)
	}
	kvRec.assertIdle(t)
}

func TestAccountAddEmailRejectsRegisteredElsewhere(t *testing.T) {
	router, d, kvRec, sign := newEmailXrpc(t)

	other := "did:plc:someone-else"
	if err := db.AddEmail(d, models.Email{Did: other, Address: "taken@example.com", Verified: true, Primary: true}); err != nil {
		t.Fatalf("AddEmail: %v", err)
	}

	rec := postJSON(t, router, "org.tangled.temp.account.addEmail", `{"email":"taken@example.com"}`, sign)
	if rec.Code != http.StatusConflict {
		t.Fatalf("status = %d, want 409; body=%s", rec.Code, rec.Body.String())
	}

	exists, err := db.CheckEmailExists(d, testActor, "taken@example.com")
	if err != nil {
		t.Fatalf("CheckEmailExists: %v", err)
	}
	if exists {
		t.Errorf("caller gained a row for the rejected address")
	}
	kvRec.assertIdle(t)
}

func TestAccountAddEmailRejectsVerifiedOwnAddress(t *testing.T) {
	router, d, kvRec, sign := newEmailXrpc(t)

	if err := db.AddEmail(d, models.Email{Did: testActor, Address: "mine@example.com", Verified: true, Primary: true}); err != nil {
		t.Fatalf("AddEmail: %v", err)
	}

	rec := postJSON(t, router, "org.tangled.temp.account.addEmail", `{"email":"mine@example.com"}`, sign)
	if rec.Code != http.StatusConflict {
		t.Fatalf("status = %d, want 409; body=%s", rec.Code, rec.Body.String())
	}

	code, err := db.GetVerificationCodeForEmail(d, testActor, "mine@example.com")
	if err != nil {
		t.Fatalf("GetVerificationCodeForEmail: %v", err)
	}
	if code != "" {
		t.Errorf("resend overwrote the state of an already-verified address")
	}
	kvRec.assertIdle(t)
}

func TestAccountAddEmailKeepsPendingVerificationDuringCooldown(t *testing.T) {
	router, d, _, sign := newEmailXrpc(t)
	const nsid = "org.tangled.temp.account.addEmail"
	send := func(email string) string {
		t.Helper()
		return captureStdout(t, func() {
			rec := postJSON(t, router, nsid, `{"email":"`+email+`"}`, sign)
			if rec.Code != http.StatusOK {
				t.Fatalf("status = %d, want 200", rec.Code)
			}
		})
	}
	const address = "retry@example.com"
	first := send(address)
	before := emailByAddress(t, d, testActor, address)
	if !strings.Contains(first, "/verify/email?token="+before.VerificationCode) {
		t.Fatal("first request did not send its verification link")
	}
	if again := send("Retry@Example.com"); again != "" {
		t.Error("second request sent another message")
	}
	after := emailByAddress(t, d, testActor, address)
	if after.VerificationCode != before.VerificationCode || !after.LastSent.Equal(*before.LastSent) {
		t.Error("second request changed the pending verification")
	}
	if rec := postJSON(t, router, "org.tangled.temp.account.deleteEmail", `{"email":"retry@example.com"}`, sign); rec.Code != http.StatusOK {
		t.Fatalf("delete status = %d, want 200", rec.Code)
	}
	if again := send(address); again != "" {
		t.Error("deleting the address restarted its cooldown")
	}
	if other := send("other@example.com"); !strings.Contains(other, "other@example.com") {
		t.Error("cooldown suppressed verification for a different address")
	}
}

func TestAccountAddEmailReleasesCooldownAfterDatabaseFailure(t *testing.T) {
	for _, test := range []struct {
		name    string
		address string
		setup   func(*testing.T, *db.DB, string)
		trigger string
	}{
		{
			name:    "insert",
			address: "insert-failure@example.com",
			setup:   func(*testing.T, *db.DB, string) {},
			trigger: `create trigger fail_email before insert on emails begin select raise(fail, 'broken'); end`,
		},
		{
			name:    "refresh",
			address: "refresh-failure@example.com",
			setup: func(t *testing.T, d *db.DB, address string) {
				t.Helper()
				if err := db.InsertUnverifiedEmail(d, testActor, address, "000000"); err != nil {
					t.Fatal(err)
				}
				if _, err := d.Exec(`update emails set last_sent = '2000-01-01T00:00:00Z' where email = ?`, address); err != nil {
					t.Fatal(err)
				}
			},
			trigger: `create trigger fail_email before update of verification_code on emails begin select raise(fail, 'broken'); end`,
		},
	} {
		t.Run(test.name, func(t *testing.T) {
			router, d, _, sign := newEmailXrpc(t)
			test.setup(t, d, test.address)
			if _, err := d.Exec(test.trigger); err != nil {
				t.Fatal(err)
			}
			body := `{"email":"` + test.address + `"}`
			if rec := postJSON(t, router, "org.tangled.temp.account.addEmail", body, sign); rec.Code != http.StatusInternalServerError {
				t.Fatalf("status = %d, want 500", rec.Code)
			}
			if _, err := d.Exec(`drop trigger fail_email`); err != nil {
				t.Fatal(err)
			}

			emitted := captureStdout(t, func() {
				if rec := postJSON(t, router, "org.tangled.temp.account.addEmail", body, sign); rec.Code != http.StatusOK {
					t.Fatalf("retry status = %d, want 200", rec.Code)
				}
			})
			if !strings.Contains(emitted, test.address) {
				t.Fatal("retry did not send the verification email")
			}
		})
	}
}

func TestAccountAddEmailResendsForUnverified(t *testing.T) {
	router, d, kvRec, sign := newEmailXrpc(t)

	if err := db.InsertUnverifiedEmail(d, testActor, "retry@example.com", "000000"); err != nil {
		t.Fatalf("InsertUnverifiedEmail: %v", err)
	}
	if _, err := d.Exec(`update emails set last_sent = '2000-01-01T00:00:00Z' where email = ?`, "retry@example.com"); err != nil {
		t.Fatal(err)
	}

	emitted := captureStdout(t, func() {
		rec := postJSON(t, router, "org.tangled.temp.account.addEmail", `{"email":"retry@example.com"}`, sign)
		if rec.Code != http.StatusOK {
			t.Fatalf("status = %d, want 200 (resend); body=%s", rec.Code, rec.Body.String())
		}
	})

	token, err := db.GetVerificationCodeForEmail(d, testActor, "retry@example.com")
	if err != nil {
		t.Fatalf("GetVerificationCodeForEmail: %v", err)
	}
	if token == "000000" {
		t.Errorf("resend kept the old verification token")
	}
	assertVerificationToken(t, token)
	if !strings.Contains(emitted, "retry@example.com") ||
		!strings.Contains(emitted, "/verify/email?token="+token) {
		t.Errorf("resend email missing address or fresh link; emitted:\n%s", emitted)
	}
	// the superseded token must not verify anything anymore
	if rec := postOpen(t, router, "org.tangled.temp.account.verifyEmail", `{"token":"000000"}`); rec.Code != http.StatusBadRequest {
		t.Errorf("superseded token status = %d, want 400", rec.Code)
	}
	row := emailByAddress(t, d, testActor, "retry@example.com")
	if row.Verified || row.VerificationCode != token {
		t.Errorf("superseded token mutated the row: %+v", row)
	}
	kvRec.assertIdle(t)
}

const verifTokenA = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"

func TestAccountVerifyEmailFirstBecomesPrimaryAndWritesKV(t *testing.T) {
	router, d, kvRec, _ := newEmailXrpc(t)

	if err := db.InsertUnverifiedEmail(d, testActor, "bob@example.com", verifTokenA); err != nil {
		t.Fatalf("InsertUnverifiedEmail: %v", err)
	}

	rec := postOpen(t, router, "org.tangled.temp.account.verifyEmail", `{"token":"`+verifTokenA+`"}`)
	if rec.Code != http.StatusOK {
		t.Fatalf("status = %d, want 200; body=%s", rec.Code, rec.Body.String())
	}
	var out tangled.TempAccountVerifyEmail_Output
	if err := json.Unmarshal(rec.Body.Bytes(), &out); err != nil {
		t.Fatalf("decode: %v; body=%s", err, rec.Body.String())
	}
	if out.Email != "bob@example.com" {
		t.Errorf("output email = %q, want bob@example.com", out.Email)
	}

	row := emailByAddress(t, d, testActor, "bob@example.com")
	if !row.Verified {
		t.Errorf("email not verified after link submission")
	}
	if !row.Primary {
		t.Errorf("first verified email not promoted to primary")
	}
	if row.VerificationCode != "" {
		t.Errorf("verification token not burned: %q", row.VerificationCode)
	}

	emailDids, primaries, _ := kvRec.snapshot()
	if len(emailDids) != 1 || emailDids[0] != "bob@example.com|"+testActor {
		t.Errorf("PutEmailDid calls = %v, want [bob@example.com|%s]", emailDids, testActor)
	}
	if len(primaries) != 1 || primaries[0] != testActor+"|bob@example.com" {
		t.Errorf("SetPrimaryEmail calls = %v, want [%s|bob@example.com]", primaries, testActor)
	}
}

func TestAccountVerifyEmailKeepsExistingPrimary(t *testing.T) {
	router, d, kvRec, _ := newEmailXrpc(t)

	if err := db.AddEmail(d, models.Email{Did: testActor, Address: "primary@example.com", Verified: true, Primary: true}); err != nil {
		t.Fatalf("AddEmail: %v", err)
	}
	if err := db.InsertUnverifiedEmail(d, testActor, "second@example.com", "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"); err != nil {
		t.Fatalf("InsertUnverifiedEmail: %v", err)
	}

	rec := postOpen(t, router, "org.tangled.temp.account.verifyEmail", `{"token":"bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"}`)
	if rec.Code != http.StatusOK {
		t.Fatalf("status = %d, want 200; body=%s", rec.Code, rec.Body.String())
	}

	row := emailByAddress(t, d, testActor, "second@example.com")
	if !row.Verified {
		t.Errorf("email not verified")
	}
	if row.Primary {
		t.Errorf("verified secondary took over an existing primary")
	}
	if row.VerificationCode != "" {
		t.Errorf("secondary verify did not burn the token: %q", row.VerificationCode)
	}
	if primary := emailByAddress(t, d, testActor, "primary@example.com"); !primary.Primary {
		t.Errorf("existing primary lost its flag")
	}

	emailDids, primaries, _ := kvRec.snapshot()
	if len(emailDids) != 1 || emailDids[0] != "second@example.com|"+testActor {
		t.Errorf("PutEmailDid calls = %v, want [second@example.com|%s]", emailDids, testActor)
	}
	if len(primaries) != 0 {
		t.Errorf("SetPrimaryEmail called for a secondary verify: %v", primaries)
	}
}

func TestAccountVerifyEmailBadToken(t *testing.T) {
	router, d, kvRec, _ := newEmailXrpc(t)

	if err := db.InsertUnverifiedEmail(d, testActor, "bob@example.com", verifTokenA); err != nil {
		t.Fatalf("InsertUnverifiedEmail: %v", err)
	}

	rec := postOpen(t, router, "org.tangled.temp.account.verifyEmail", `{"token":"ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff"}`)
	if rec.Code != http.StatusBadRequest {
		t.Fatalf("status = %d, want 400; body=%s", rec.Code, rec.Body.String())
	}

	row := emailByAddress(t, d, testActor, "bob@example.com")
	if row.Verified {
		t.Errorf("email verified despite bad token")
	}
	if row.VerificationCode != verifTokenA {
		t.Errorf("bad token mutated the stored verification token")
	}
	if row.Primary {
		t.Errorf("row promoted despite bad token")
	}
	kvRec.assertIdle(t)
}

func TestAccountVerifyEmailTokenSingleUse(t *testing.T) {
	router, d, _, _ := newEmailXrpc(t)

	if err := db.InsertUnverifiedEmail(d, testActor, "bob@example.com", verifTokenA); err != nil {
		t.Fatalf("InsertUnverifiedEmail: %v", err)
	}

	body := `{"token":"` + verifTokenA + `"}`
	if rec := postOpen(t, router, "org.tangled.temp.account.verifyEmail", body); rec.Code != http.StatusOK {
		t.Fatalf("first use status = %d, want 200; body=%s", rec.Code, rec.Body.String())
	}
	if rec := postOpen(t, router, "org.tangled.temp.account.verifyEmail", body); rec.Code != http.StatusBadRequest {
		t.Fatalf("second use status = %d, want 400 (burned token)", rec.Code)
	}
}

func TestAccountVerifyEmailTokenConcurrent(t *testing.T) {
	router, d, kvRec, _ := newEmailXrpc(t)

	if err := db.InsertUnverifiedEmail(d, testActor, "bob@example.com", verifTokenA); err != nil {
		t.Fatalf("InsertUnverifiedEmail: %v", err)
	}

	body := `{"token":"` + verifTokenA + `"}`
	nsid := "org.tangled.temp.account.verifyEmail"
	serve := func() int {
		req := httptest.NewRequest(http.MethodPost, "/"+nsid, strings.NewReader(body))
		rec := httptest.NewRecorder()
		router.ServeHTTP(rec, req)
		return rec.Code
	}
	codes := make(chan int, 2)
	go func() { codes <- serve() }()
	go func() { codes <- serve() }()

	got := []int{<-codes, <-codes}
	sort.Ints(got)
	if got[0] != http.StatusOK || got[1] != http.StatusBadRequest {
		t.Fatalf("concurrent statuses = %v, want one 200 and one 400", got)
	}

	row := emailByAddress(t, d, testActor, "bob@example.com")
	if !row.Verified || !row.Primary {
		t.Errorf("winner state: verified=%v primary=%v, want both true", row.Verified, row.Primary)
	}
	if row.VerificationCode != "" {
		t.Errorf("token not burned after concurrent verify: %q", row.VerificationCode)
	}
	emailDids, primaries, _ := kvRec.snapshot()
	if len(emailDids) != 1 || len(primaries) != 1 {
		t.Errorf("KV calls = %v / %v, want exactly one of each", emailDids, primaries)
	}
}

func TestAccountSetPrimaryEmailWritesKV(t *testing.T) {
	router, d, kvRec, sign := newEmailXrpc(t)

	const oldPrimary = "primary@example.com"
	const newPrimary = "secondary@example.com"
	if err := db.AddEmail(d, models.Email{Did: testActor, Address: oldPrimary, Verified: true, Primary: true}); err != nil {
		t.Fatalf("AddEmail: %v", err)
	}
	seedVerifiedSecondary(t, d, testActor, newPrimary)

	rec := postJSON(t, router, "org.tangled.temp.account.setPrimaryEmail", `{"email":"secondary@example.com"}`, sign)
	if rec.Code != http.StatusOK {
		t.Fatalf("status = %d, want 200; body=%s", rec.Code, rec.Body.String())
	}

	emailDids, primaries, _ := kvRec.snapshot()
	if len(emailDids) != 1 || emailDids[0] != newPrimary+"|"+testActor {
		t.Errorf("PutEmailDid calls = %v, want [%s|%s]", emailDids, newPrimary, testActor)
	}
	if len(primaries) != 1 || primaries[0] != testActor+"|"+newPrimary {
		t.Errorf("SetPrimaryEmail calls = %v, want [%s|%s]", primaries, testActor, newPrimary)
	}

	got := emailByAddress(t, d, testActor, newPrimary)
	if !got.Primary {
		t.Errorf("db did not promote %s", newPrimary)
	}
	if old := emailByAddress(t, d, testActor, oldPrimary); old.Primary {
		t.Errorf("db kept %s as primary", oldPrimary)
	}
}

func TestAccountDeleteEmailWritesKV(t *testing.T) {
	router, d, kvRec, sign := newEmailXrpc(t)

	const primary = "primary@example.com"
	const secondary = "secondary@example.com"
	if err := db.AddEmail(d, models.Email{Did: testActor, Address: primary, Verified: true, Primary: true}); err != nil {
		t.Fatalf("AddEmail: %v", err)
	}
	seedVerifiedSecondary(t, d, testActor, secondary)

	rec := postJSON(t, router, "org.tangled.temp.account.deleteEmail", `{"email":"secondary@example.com"}`, sign)
	if rec.Code != http.StatusOK {
		t.Fatalf("status = %d, want 200; body=%s", rec.Code, rec.Body.String())
	}

	_, _, deletes := kvRec.snapshot()
	if len(deletes) != 1 || deletes[0] != secondary {
		t.Errorf("DeleteEmailKey calls = %v, want [%s]", deletes, secondary)
	}

	emails, err := db.GetAllEmails(d, testActor)
	if err != nil {
		t.Fatalf("GetAllEmails: %v", err)
	}
	for _, e := range emails {
		if e.Address == secondary {
			t.Errorf("deleted row %s still present", secondary)
		}
		if e.Address == primary && !e.Primary {
			t.Errorf("primary flag lost on %s", primary)
		}
	}
}

func TestAccountDeleteUnverifiedEmail(t *testing.T) {
	router, d, kvRec, sign := newEmailXrpc(t)

	if err := db.InsertUnverifiedEmail(d, testActor, "pending@example.com", "111111"); err != nil {
		t.Fatalf("InsertUnverifiedEmail: %v", err)
	}

	rec := postJSON(t, router, "org.tangled.temp.account.deleteEmail", `{"email":"pending@example.com"}`, sign)
	if rec.Code != http.StatusOK {
		t.Fatalf("status = %d, want 200; body=%s", rec.Code, rec.Body.String())
	}

	emails, err := db.GetAllEmails(d, testActor)
	if err != nil {
		t.Fatalf("GetAllEmails: %v", err)
	}
	if len(emails) != 0 {
		t.Errorf("pending row not removed: %+v", emails)
	}
	_, _, deletes := kvRec.snapshot()
	if len(deletes) != 1 || deletes[0] != "pending@example.com" {
		t.Errorf("DeleteEmailKey calls = %v, want [pending@example.com]", deletes)
	}
}

func TestAccountDeletePrimaryRejected(t *testing.T) {
	router, d, kvRec, sign := newEmailXrpc(t)

	if err := db.AddEmail(d, models.Email{Did: testActor, Address: "primary@example.com", Verified: true, Primary: true}); err != nil {
		t.Fatalf("AddEmail: %v", err)
	}

	rec := postJSON(t, router, "org.tangled.temp.account.deleteEmail", `{"email":"primary@example.com"}`, sign)
	if rec.Code != http.StatusBadRequest {
		t.Fatalf("status = %d, want 400; body=%s", rec.Code, rec.Body.String())
	}

	row := emailByAddress(t, d, testActor, "primary@example.com")
	if !row.Primary {
		t.Errorf("primary flag dropped despite rejection")
	}
	_, _, deletes := kvRec.snapshot()
	if len(deletes) != 0 {
		t.Errorf("KV delete called despite rejection: %v", deletes)
	}
}
