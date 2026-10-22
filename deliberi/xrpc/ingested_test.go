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

func ingestedAt(t *testing.T, router http.Handler, uri string) *httptest.ResponseRecorder {
	t.Helper()
	req := httptest.NewRequest(http.MethodGet, "/_ingested?uri="+uri, nil)
	rec := httptest.NewRecorder()
	router.ServeHTTP(rec, req)
	return rec
}

func TestIngestedAnswersWithTheRevAndCidInDev(t *testing.T) {
	_, router, d, _ := newTestXrpcFull(t, func(x *Xrpc) { x.Config.Dev = true })
	if err := db.PutRev(d, ingestedUri, "3rev"); err != nil {
		t.Fatalf("PutRev: %v", err)
	}
	if err := db.PutEntity(d, ingestedUri, db.Entity{Title: "t", Kind: models.EntityKindIssue, Cid: "bafycid"}); err != nil {
		t.Fatalf("PutEntity: %v", err)
	}

	rec := ingestedAt(t, router, ingestedUri)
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
	_, router, _, _ := newTestXrpcFull(t, func(x *Xrpc) { x.Config.Dev = true })
	rec := ingestedAt(t, router, ingestedUri)
	if rec.Code != http.StatusNotFound {
		t.Fatalf("status = %d, want 404", rec.Code)
	}
	if ct := rec.Header().Get("Content-Type"); ct != "application/json" {
		t.Errorf("content type = %q, a json 404 is how the route is told from a missing one", ct)
	}
}

func TestIngestedRouteDoesNotExistOutsideDev(t *testing.T) {
	_, router, d, _ := newTestXrpcFull(t, nil)
	if err := db.PutRev(d, ingestedUri, "3rev"); err != nil {
		t.Fatalf("PutRev: %v", err)
	}
	rec := ingestedAt(t, router, ingestedUri)
	if rec.Code != http.StatusNotFound || rec.Header().Get("Content-Type") == "application/json" {
		t.Fatalf("answer = %d %q, want chi's plain 404", rec.Code, rec.Header().Get("Content-Type"))
	}
}

func TestIngestedIsAServerErrorWhenTheDbBreaks(t *testing.T) {
	_, router, d, _ := newTestXrpcFull(t, func(x *Xrpc) { x.Config.Dev = true })
	if err := d.Close(); err != nil {
		t.Fatalf("close: %v", err)
	}
	if rec := ingestedAt(t, router, ingestedUri); rec.Code != http.StatusInternalServerError {
		t.Fatalf("status = %d, want 500 so a broken db isn't read as not yet", rec.Code)
	}
}
