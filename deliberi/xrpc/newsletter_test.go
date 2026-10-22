package xrpc

import (
	"database/sql"
	"encoding/json"
	"errors"
	"net/http"
	"testing"

	tangled "tangled.org/core/api/org_tangled"
	db "tangled.org/core/deliberi/db"
	"tangled.org/core/deliberi/models"
)

type newsletterRow struct {
	status string
	email  sql.NullString
}

func newsletterPref(t *testing.T, d *db.DB, did string) (newsletterRow, bool) {
	t.Helper()
	var row newsletterRow
	err := d.QueryRow(`select status, email from newsletter_preferences where user_did = ?`, did).Scan(&row.status, &row.email)
	if errors.Is(err, sql.ErrNoRows) {
		return row, false
	}
	if err != nil {
		t.Fatalf("query newsletter_preferences: %v", err)
	}
	return row, true
}

func assertErrorTag(t *testing.T, body []byte, want string) {
	t.Helper()
	var out struct {
		Error string `json:"error"`
	}
	if err := json.Unmarshal(body, &out); err != nil {
		t.Fatalf("decode error body: %v; body=%s", err, body)
	}
	if out.Error != want {
		t.Errorf("error = %q, want %q", out.Error, want)
	}
}

func TestSubscribeNewsletterUsesVerifiedPrimary(t *testing.T) {
	router, d, _, sign := newEmailXrpc(t)
	if err := db.AddEmail(d, models.Email{Did: testActor, Address: "alice@example.com", Verified: true, Primary: true}); err != nil {
		t.Fatalf("AddEmail: %v", err)
	}
	if err := db.AddEmail(d, models.Email{Did: testActor, Address: "alt@example.com", Verified: true}); err != nil {
		t.Fatalf("AddEmail: %v", err)
	}

	rec := postJSON(t, router, tangled.TempAccountSubscribeNewsletterNSID, "", sign)
	if rec.Code != http.StatusOK {
		t.Fatalf("status = %d, want 200; body=%s", rec.Code, rec.Body.String())
	}

	row, ok := newsletterPref(t, d, testActor)
	if !ok {
		t.Fatal("no newsletter preference row")
	}
	if row.status != db.NewsletterStatusSubscribed || row.email.String != "alice@example.com" {
		t.Errorf("row = %+v, want subscribed with alice@example.com", row)
	}
}

func TestSubscribeNewsletterRejectsMissingOrUnverifiedPrimary(t *testing.T) {
	for name, seed := range map[string]func(*db.DB) error{
		"no email": func(*db.DB) error { return nil },
		"unverified primary": func(d *db.DB) error {
			return db.AddEmail(d, models.Email{Did: testActor, Address: "pending@example.com", VerificationCode: "pending"})
		},
	} {
		t.Run(name, func(t *testing.T) {
			router, d, _, sign := newEmailXrpc(t)
			if err := seed(d); err != nil {
				t.Fatalf("seed: %v", err)
			}

			rec := postJSON(t, router, tangled.TempAccountSubscribeNewsletterNSID, "", sign)
			if rec.Code != http.StatusBadRequest {
				t.Fatalf("status = %d, want 400; body=%s", rec.Code, rec.Body.String())
			}
			assertErrorTag(t, rec.Body.Bytes(), "NoVerifiedPrimaryEmail")
			if row, ok := newsletterPref(t, d, testActor); ok {
				t.Errorf("rejected subscribe wrote a row: %+v", row)
			}
		})
	}
}

func TestDismissNewsletterKeepsSubscribedAddress(t *testing.T) {
	router, d, _, sign := newEmailXrpc(t)
	if err := db.AddEmail(d, models.Email{Did: testActor, Address: "alice@example.com", Verified: true, Primary: true}); err != nil {
		t.Fatalf("AddEmail: %v", err)
	}

	if rec := postJSON(t, router, tangled.TempAccountSubscribeNewsletterNSID, "", sign); rec.Code != http.StatusOK {
		t.Fatalf("subscribe status = %d; body=%s", rec.Code, rec.Body.String())
	}
	if rec := postJSON(t, router, tangled.TempAccountDismissNewsletterNSID, "", sign); rec.Code != http.StatusOK {
		t.Fatalf("dismiss status = %d; body=%s", rec.Code, rec.Body.String())
	}

	row, ok := newsletterPref(t, d, testActor)
	if !ok {
		t.Fatal("no newsletter preference row")
	}
	if row.status != db.NewsletterStatusDismissed || row.email.String != "alice@example.com" {
		t.Errorf("row = %+v, want dismissed keeping alice@example.com", row)
	}
}

func TestDismissNewsletterWithoutEmail(t *testing.T) {
	router, d, _, sign := newEmailXrpc(t)

	if rec := postJSON(t, router, tangled.TempAccountDismissNewsletterNSID, "", sign); rec.Code != http.StatusOK {
		t.Fatalf("status = %d; body=%s", rec.Code, rec.Body.String())
	}

	row, ok := newsletterPref(t, d, testActor)
	if !ok {
		t.Fatal("no newsletter preference row")
	}
	if row.status != db.NewsletterStatusDismissed || row.email.Valid {
		t.Errorf("row = %+v, want dismissed with null email", row)
	}
}
