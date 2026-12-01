package xrpc

import (
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"testing"

	"tangled.org/core/deliberi/db"
	"tangled.org/core/deliberi/models"
)

const ingestedUri = "at://did:plc:repo/org.tangled.track.ticket/1"
const ingestedToken = "test-ingested-token"

func enableIngested(x *Xrpc) {
	x.Config.Dev = true
	x.Config.IngestedToken = ingestedToken
}

func ingestedAt(t *testing.T, router http.Handler, uri, token string) *httptest.ResponseRecorder {
	t.Helper()
	req := httptest.NewRequest(http.MethodGet, "/_ingested?uri="+uri, nil)
	if token != "" {
		req.Header.Set("Authorization", "Bearer "+token)
	}
	rec := httptest.NewRecorder()
	router.ServeHTTP(rec, req)
	return rec
}

func TestIngestedDoesNotExposePrivateRecordsWithoutAuthorization(t *testing.T) {
	_, router, d, _ := newTestXrpcFull(t, enableIngested)
	if err := db.MarkPrivate(d, "did:plc:repo"); err != nil {
		t.Fatalf("MarkPrivate: %v", err)
	}
	if err := db.PutRev(d, ingestedUri, "private-rev"); err != nil {
		t.Fatalf("PutRev: %v", err)
	}
	if err := db.PutEntity(d, ingestedUri, db.Entity{Title: "t", Kind: models.EntityKindIssue, Cid: "private-cid"}); err != nil {
		t.Fatalf("PutEntity: %v", err)
	}
	for _, token := range []string{"", "wrong-token"} {
		rec := ingestedAt(t, router, ingestedUri, token)
		missing := ingestedAt(t, router, ingestedUri+"missing", token)
		if rec.Code != http.StatusUnauthorized || rec.Code != missing.Code || rec.Body.String() != missing.Body.String() {
			t.Fatalf("unauthorized answer = %d %s, want same 401 as an unknown URI", rec.Code, rec.Body)
		}
	}
	if rec := ingestedAt(t, router, ingestedUri, ingestedToken); rec.Code != http.StatusOK || rec.Header().Get("Cache-Control") != "no-store" {
		t.Fatalf("authorized answer = %d (%s), want 200 no-store", rec.Code, rec.Header().Get("Cache-Control"))
	}
}

func TestIngestedAnswersWithTheRevAndCidInDev(t *testing.T) {
	_, router, d, _ := newTestXrpcFull(t, enableIngested)
	if err := db.PutRev(d, ingestedUri, "3rev"); err != nil {
		t.Fatalf("PutRev: %v", err)
	}
	if err := db.PutEntity(d, ingestedUri, db.Entity{Title: "t", Kind: models.EntityKindIssue, Cid: "bafycid"}); err != nil {
		t.Fatalf("PutEntity: %v", err)
	}

	rec := ingestedAt(t, router, ingestedUri, ingestedToken)
	if rec.Code != http.StatusOK {
		t.Fatalf("status = %d, want 200: %s", rec.Code, rec.Body)
	}
	var out ingestedOutput
	if err := json.Unmarshal(rec.Body.Bytes(), &out); err != nil {
		t.Fatalf("decode: %v", err)
	}
	if out.Rev != "3rev" || out.Cid != "bafycid" {
		t.Errorf("answer = %+v, want rev 3rev and cid bafycid", out)
	}
}

func TestIngestedIsNotFoundForAnUnknownRecordInDev(t *testing.T) {
	_, router, _, _ := newTestXrpcFull(t, enableIngested)
	rec := ingestedAt(t, router, ingestedUri, ingestedToken)
	if rec.Code != http.StatusNotFound {
		t.Fatalf("status = %d, want 404", rec.Code)
	}
	if ct := rec.Header().Get("Content-Type"); ct != "application/json" {
		t.Errorf("content type = %q, a json 404 is how the route is told from a missing one", ct)
	}
}

func TestIngestedRouteNeedsDevAndAToken(t *testing.T) {
	for _, config := range []func(*Xrpc){
		func(x *Xrpc) { x.Config.Dev = true },
		func(x *Xrpc) { x.Config.IngestedToken = ingestedToken },
	} {
		testIngestedRouteMissing(t, config)
	}
}

func testIngestedRouteMissing(t *testing.T, config func(*Xrpc)) {
	t.Helper()
	_, router, d, _ := newTestXrpcFull(t, config)
	if err := db.PutRev(d, ingestedUri, "3rev"); err != nil {
		t.Fatalf("PutRev: %v", err)
	}
	rec := ingestedAt(t, router, ingestedUri, ingestedToken)
	if rec.Code != http.StatusNotFound || rec.Header().Get("Content-Type") == "application/json" {
		t.Fatalf("answer = %d %q, want chi's plain 404", rec.Code, rec.Header().Get("Content-Type"))
	}
}

func TestIngestedIsAServerErrorWhenTheDbBreaks(t *testing.T) {
	_, router, d, _ := newTestXrpcFull(t, enableIngested)
	if err := d.Close(); err != nil {
		t.Fatalf("close: %v", err)
	}
	if rec := ingestedAt(t, router, ingestedUri, ingestedToken); rec.Code != http.StatusInternalServerError {
		t.Fatalf("status = %d, want 500 so a broken db isn't read as not yet", rec.Code)
	}
}
