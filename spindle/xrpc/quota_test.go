package xrpc

import (
	"bytes"
	"context"
	"encoding/json"
	"log/slog"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"

	"github.com/bluesky-social/indigo/atproto/syntax"
	"tangled.org/core/api/org_tangled"
	"tangled.org/core/rbac"
	"tangled.org/core/spindle/config"
	"tangled.org/core/spindle/db"
	"tangled.org/core/spindle/quota"
)

func setupQuotaTestXrpc(t *testing.T) (*testXrpc, syntax.DID, syntax.DID) {
	t.Helper()
	d, e := newTestXrpcDB(t)

	ownerDid := syntax.DID("did:plc:spindleowner")
	nonOwnerDid := syntax.DID("did:plc:otheruser")

	if err := e.AddSpindle(rbac.ThisServer); err != nil {
		t.Fatalf("AddSpindle: %v", err)
	}
	if err := e.AddSpindleOwner(rbac.ThisServer, ownerDid.String()); err != nil {
		t.Fatalf("AddSpindleOwner: %v", err)
	}

	qs := db.NewQuotaStore(d, quota.Defaults{})

	x := &testXrpc{
		Logger:     slog.Default(),
		Db:         d,
		Enforcer:   e,
		Config:     &config.Config{Server: config.Server{Owner: ownerDid.String()}},
		QuotaStore: qs,
	}

	return x, ownerDid, nonOwnerDid
}

func sendSetLimit(x *testXrpc, actor syntax.DID, input org_tangled.TempSpindleQuotaSet_Input) (*httptest.ResponseRecorder, int) {
	body, _ := json.Marshal(input)
	req := httptest.NewRequest(http.MethodPost, "/"+org_tangled.TempSpindleQuotaSetNSID, bytes.NewReader(body))
	if actor != "" {
		ctx := context.WithValue(req.Context(), ActorDid, actor)
		req = req.WithContext(ctx)
	}
	w := httptest.NewRecorder()
	x.SetLimit(w, req)
	return w, w.Code
}

func sendUnsetLimit(x *testXrpc, actor syntax.DID, input org_tangled.TempSpindleQuotaUnset_Input) (*httptest.ResponseRecorder, int) {
	body, _ := json.Marshal(input)
	req := httptest.NewRequest(http.MethodPost, "/"+org_tangled.TempSpindleQuotaUnsetNSID, bytes.NewReader(body))
	if actor != "" {
		ctx := context.WithValue(req.Context(), ActorDid, actor)
		req = req.WithContext(ctx)
	}
	w := httptest.NewRecorder()
	x.UnsetLimit(w, req)
	return w, w.Code
}

func sendListLimits(x *testXrpc, actor syntax.DID) (*httptest.ResponseRecorder, int) {
	req := httptest.NewRequest(http.MethodGet, "/"+org_tangled.TempSpindleQuotaListNSID, nil)
	if actor != "" {
		ctx := context.WithValue(req.Context(), ActorDid, actor)
		req = req.WithContext(ctx)
	}
	w := httptest.NewRecorder()
	x.ListLimits(w, req)
	return w, w.Code
}

func sendGetLimit(x *testXrpc, actor syntax.DID, query string) (*httptest.ResponseRecorder, int) {
	path := "/" + org_tangled.TempSpindleQuotaGetNSID
	if query != "" {
		path += "?" + query
	}
	req := httptest.NewRequest(http.MethodGet, path, nil)
	if actor != "" {
		ctx := context.WithValue(req.Context(), ActorDid, actor)
		req = req.WithContext(ctx)
	}
	w := httptest.NewRecorder()
	x.GetLimit(w, req)
	return w, w.Code
}

func sendGetUsage(x *testXrpc, actor syntax.DID, query string) (*httptest.ResponseRecorder, int) {
	path := "/" + org_tangled.TempSpindleQuotaUsageNSID
	if query != "" {
		path += "?" + query
	}
	req := httptest.NewRequest(http.MethodGet, path, nil)
	if actor != "" {
		ctx := context.WithValue(req.Context(), ActorDid, actor)
		req = req.WithContext(ctx)
	}
	w := httptest.NewRecorder()
	x.GetUsage(w, req)
	return w, w.Code
}

func TestQuota_OwnerAuth(t *testing.T) {
	x, ownerDid, nonOwnerDid := setupQuotaTestXrpc(t)

	limitVal := int64(10)
	setInput := org_tangled.TempSpindleQuotaSet_Input{
		Did:      "did:plc:alice",
		Resource: "workflows",
		Limit:    &limitVal,
	}

	w, code := sendSetLimit(x, ownerDid, setInput)
	if code != http.StatusOK {
		t.Fatalf("expected 200 for owner set limit, got %d (body: %s)", code, w.Body.String())
	}

	w, code = sendSetLimit(x, nonOwnerDid, setInput)
	if code != http.StatusUnauthorized {
		t.Fatalf("expected 401 for non-owner set limit, got %d", code)
	}

	w, code = sendSetLimit(x, "", setInput)
	if code != http.StatusUnauthorized {
		t.Fatalf("expected 401 for missing actor set limit, got %d", code)
	}

	w, code = sendListLimits(x, ownerDid)
	if code != http.StatusOK {
		t.Fatalf("expected 200 for owner list limits, got %d", code)
	}
	w, code = sendListLimits(x, nonOwnerDid)
	if code != http.StatusUnauthorized {
		t.Fatalf("expected 401 for non-owner list limits, got %d", code)
	}
	w, code = sendListLimits(x, "")
	if code != http.StatusUnauthorized {
		t.Fatalf("expected 401 for missing actor list limits, got %d", code)
	}

	w, code = sendGetUsage(x, ownerDid, "")
	if code != http.StatusOK {
		t.Fatalf("expected 200 for owner usage, got %d", code)
	}
	w, code = sendGetUsage(x, nonOwnerDid, "")
	if code != http.StatusUnauthorized {
		t.Fatalf("expected 401 for non-owner usage, got %d", code)
	}
	w, code = sendGetUsage(x, "", "")
	if code != http.StatusUnauthorized {
		t.Fatalf("expected 401 for missing actor usage, got %d", code)
	}

	unsetInput := org_tangled.TempSpindleQuotaUnset_Input{
		Did:      "did:plc:alice",
		Resource: "workflows",
	}
	w, code = sendUnsetLimit(x, nonOwnerDid, unsetInput)
	if code != http.StatusUnauthorized {
		t.Fatalf("expected 401 for non-owner unset limit, got %d", code)
	}
	w, code = sendUnsetLimit(x, "", unsetInput)
	if code != http.StatusUnauthorized {
		t.Fatalf("expected 401 for missing actor unset limit, got %d", code)
	}

	limits, err := x.QuotaStore.ListLimits(t.Context())
	if err != nil {
		t.Fatal(err)
	}
	var aliceLimit *quota.Limit
	for i, l := range limits {
		if l.DID == "did:plc:alice" && l.Resource == "workflows" {
			aliceLimit = &limits[i]
		}
	}
	if aliceLimit == nil || aliceLimit.Limit != limitVal {
		t.Fatalf("alice's limit changed by rejected unsets: %+v", aliceLimit)
	}

	w, code = sendUnsetLimit(x, ownerDid, unsetInput)
	if code != http.StatusOK {
		t.Fatalf("expected 200 for owner unset limit, got %d", code)
	}
}

func TestQuota_ValidationErrors(t *testing.T) {
	x, ownerDid, _ := setupQuotaTestXrpc(t)

	limitVal := int64(10)
	unlimitedTrue := true

	tests := []struct {
		name  string
		input org_tangled.TempSpindleQuotaSet_Input
	}{
		{
			name: "invalid DID",
			input: org_tangled.TempSpindleQuotaSet_Input{
				Did:      "alice",
				Resource: "workflows",
				Limit:    &limitVal,
			},
		},
		{
			name: "malformed DID did:",
			input: org_tangled.TempSpindleQuotaSet_Input{
				Did:      "did:",
				Resource: "workflows",
				Limit:    &limitVal,
			},
		},
		{
			name: "malformed DID notadid",
			input: org_tangled.TempSpindleQuotaSet_Input{
				Did:      "notadid",
				Resource: "workflows",
				Limit:    &limitVal,
			},
		},
		{
			name: "empty resource",
			input: org_tangled.TempSpindleQuotaSet_Input{
				Did:      "did:plc:alice",
				Resource: "",
				Limit:    &limitVal,
			},
		},
		{
			name: "resource too long",
			input: org_tangled.TempSpindleQuotaSet_Input{
				Did:      "did:plc:alice",
				Resource: strings.Repeat("a", 65),
				Limit:    &limitVal,
			},
		},
		{
			name: "missing limit and unlimited",
			input: org_tangled.TempSpindleQuotaSet_Input{
				Did:      "did:plc:alice",
				Resource: "workflows",
			},
		},
		{
			name: "conflicting limit and unlimited",
			input: org_tangled.TempSpindleQuotaSet_Input{
				Did:       "did:plc:alice",
				Resource:  "workflows",
				Limit:     &limitVal,
				Unlimited: &unlimitedTrue,
			},
		},
		{
			name: "negative limit",
			input: func() org_tangled.TempSpindleQuotaSet_Input {
				neg := int64(-5)
				return org_tangled.TempSpindleQuotaSet_Input{
					Did:      "did:plc:alice",
					Resource: "workflows",
					Limit:    &neg,
				}
			}(),
		},
		{
			name: "zero limit",
			input: func() org_tangled.TempSpindleQuotaSet_Input {
				zero := int64(0)
				return org_tangled.TempSpindleQuotaSet_Input{
					Did:      "did:plc:alice",
					Resource: "workflows",
					Limit:    &zero,
				}
			}(),
		},
	}

	for _, tc := range tests {
		t.Run(tc.name, func(t *testing.T) {
			w, code := sendSetLimit(x, ownerDid, tc.input)
			if code != http.StatusBadRequest {
				t.Fatalf("expected 400 for %s, got %d (body: %s)", tc.name, code, w.Body.String())
			}
		})
	}

	unsetTests := []struct {
		name  string
		input org_tangled.TempSpindleQuotaUnset_Input
	}{
		{
			name: "invalid did unset",
			input: org_tangled.TempSpindleQuotaUnset_Input{
				Did:      "not-a-did",
				Resource: "workflows",
			},
		},
		{
			name: "malformed DID did: unset",
			input: org_tangled.TempSpindleQuotaUnset_Input{
				Did:      "did:",
				Resource: "workflows",
			},
		},
		{
			name: "malformed DID notadid unset",
			input: org_tangled.TempSpindleQuotaUnset_Input{
				Did:      "notadid",
				Resource: "workflows",
			},
		},
		{
			name: "empty resource unset",
			input: org_tangled.TempSpindleQuotaUnset_Input{
				Did:      "did:plc:alice",
				Resource: "",
			},
		},
	}

	for _, tc := range unsetTests {
		t.Run(tc.name, func(t *testing.T) {
			w, code := sendUnsetLimit(x, ownerDid, tc.input)
			if code != http.StatusBadRequest {
				t.Fatalf("expected 400 for %s, got %d (body: %s)", tc.name, code, w.Body.String())
			}
		})
	}

	usageTests := []struct {
		name  string
		query string
	}{
		{
			name:  "invalid scope query",
			query: "scope=invalid",
		},
		{
			name:  "invalid did query",
			query: "did=notadid",
		},
		{
			name:  "malformed DID did: query",
			query: "did=did:",
		},
		{
			name:  "malformed DID notadid query",
			query: "did=notadid",
		},
	}

	for _, tc := range usageTests {
		t.Run(tc.name, func(t *testing.T) {
			w, code := sendGetUsage(x, ownerDid, tc.query)
			if code != http.StatusBadRequest {
				t.Fatalf("expected 400 for %s, got %d (body: %s)", tc.name, code, w.Body.String())
			}
		})
	}
}

func TestQuota_RoundTrip(t *testing.T) {
	x, ownerDid, _ := setupQuotaTestXrpc(t)

	limit1 := int64(10)
	limit2 := int64(524288000) // 500 MiB in raw bytes
	unlimited := true

	w, code := sendSetLimit(x, ownerDid, org_tangled.TempSpindleQuotaSet_Input{
		Did:      "did:plc:alice",
		Resource: "workflows",
		Limit:    &limit1,
	})
	if code != http.StatusOK {
		t.Fatalf("expected 200 for set workflows, got %d (body: %s)", code, w.Body.String())
	}

	w, code = sendSetLimit(x, ownerDid, org_tangled.TempSpindleQuotaSet_Input{
		Did:      "did:plc:alice",
		Resource: "cache_storage_bytes",
		Limit:    &limit2,
	})
	if code != http.StatusOK {
		t.Fatalf("expected 200 for set cache_storage_bytes, got %d", code)
	}

	w, code = sendSetLimit(x, ownerDid, org_tangled.TempSpindleQuotaSet_Input{
		Did:       "did:plc:repo123",
		Resource:  "vcpus",
		Unlimited: &unlimited,
	})
	if code != http.StatusOK {
		t.Fatalf("expected 200 for set repo vcpus unlimited, got %d", code)
	}

	w, code = sendListLimits(x, ownerDid)
	if code != http.StatusOK {
		t.Fatalf("expected 200 for list limits, got %d", code)
	}
	var listOut org_tangled.TempSpindleQuotaList_Output
	if err := json.Unmarshal(w.Body.Bytes(), &listOut); err != nil {
		t.Fatalf("failed to unmarshal list limits output: %v", err)
	}
	if len(listOut.Limits) != 3 {
		t.Fatalf("expected 3 limits, got %d (%+v)", len(listOut.Limits), listOut.Limits)
	}

	foundUserWorkflows := false
	foundUserCache := false
	foundRepoVcpus := false
	for _, l := range listOut.Limits {
		if l.Did == "did:plc:alice" && l.Resource == "workflows" {
			if l.Limit != 10 {
				t.Errorf("expected limit 10, got %d", l.Limit)
			}
			foundUserWorkflows = true
		}
		if l.Did == "did:plc:alice" && l.Resource == "cache_storage_bytes" {
			if l.Limit != 524288000 {
				t.Errorf("expected limit 524288000, got %d", l.Limit)
			}
			foundUserCache = true
		}
		if l.Did == "did:plc:repo123" && l.Resource == "vcpus" {
			if l.Limit != -1 {
				t.Errorf("expected limit -1 for unlimited, got %d", l.Limit)
			}
			foundRepoVcpus = true
		}
	}
	if !foundUserWorkflows || !foundUserCache || !foundRepoVcpus {
		t.Fatalf("did not find all expected limits: userWorkflows=%v, userCache=%v, repoVcpus=%v",
			foundUserWorkflows, foundUserCache, foundRepoVcpus)
	}

	res, err := x.QuotaStore.Reserve(context.Background(), quota.ReserveRequest{
		ID:   "res-1",
		Kind: quota.KindWorkflow,
		Key:  "job-1",
		Identity: quota.Identity{
			OwnerDID: "did:plc:alice",
			RepoDID:  "did:plc:repo123",
		},
		Resources: quota.Resources{
			quota.ResourceWorkflows: 2,
		},
	})
	if err != nil || !res.Allowed {
		t.Fatalf("failed to reserve test usage: %v (res: %+v)", err, res)
	}

	w, code = sendGetUsage(x, ownerDid, "")
	if code != http.StatusOK {
		t.Fatalf("expected 200 for usage query, got %d", code)
	}
	var usageOut org_tangled.TempSpindleQuotaUsage_Output
	if err := json.Unmarshal(w.Body.Bytes(), &usageOut); err != nil {
		t.Fatalf("failed to unmarshal usage output: %v", err)
	}
	if len(usageOut.Usages) == 0 {
		t.Fatalf("expected at least 1 usage row, got 0")
	}

	w, code = sendGetUsage(x, ownerDid, "scope=user&did=did:plc:alice")
	if code != http.StatusOK {
		t.Fatalf("expected 200 for filtered usage, got %d", code)
	}
	var userUsageOut org_tangled.TempSpindleQuotaUsage_Output
	if err := json.Unmarshal(w.Body.Bytes(), &userUsageOut); err != nil {
		t.Fatalf("failed to unmarshal filtered usage: %v", err)
	}
	if len(userUsageOut.Usages) != 1 || userUsageOut.Usages[0].Used != 2 {
		t.Fatalf("unexpected filtered user usage: %+v", userUsageOut.Usages)
	}

	w, code = sendGetUsage(x, ownerDid, "scope=user&did=did:plc:nonexistent")
	if code != http.StatusOK {
		t.Fatalf("expected 200 for empty filtered usage, got %d", code)
	}
	var emptyUsageOut org_tangled.TempSpindleQuotaUsage_Output
	if err := json.Unmarshal(w.Body.Bytes(), &emptyUsageOut); err != nil {
		t.Fatalf("failed to unmarshal empty usage output: %v", err)
	}
	if len(emptyUsageOut.Usages) != 0 {
		t.Fatalf("expected 0 usages for nonexistent did, got %d", len(emptyUsageOut.Usages))
	}

	w, code = sendUnsetLimit(x, ownerDid, org_tangled.TempSpindleQuotaUnset_Input{
		Did:      "did:plc:alice",
		Resource: "workflows",
	})
	if code != http.StatusOK {
		t.Fatalf("expected 200 for unset limit, got %d", code)
	}

	w, code = sendListLimits(x, ownerDid)
	if code != http.StatusOK {
		t.Fatalf("expected 200 for list limits after unset, got %d", code)
	}
	var afterUnsetOut org_tangled.TempSpindleQuotaList_Output
	if err := json.Unmarshal(w.Body.Bytes(), &afterUnsetOut); err != nil {
		t.Fatalf("failed to unmarshal list limits output: %v", err)
	}
	if len(afterUnsetOut.Limits) != 2 {
		t.Fatalf("expected 2 limits after unset, got %d", len(afterUnsetOut.Limits))
	}
	for _, l := range afterUnsetOut.Limits {
		if l.Did == "did:plc:alice" && l.Resource == "workflows" {
			t.Fatalf("expected workflows limit to be removed, but still present")
		}
	}
}

// unset and unlimited are different answers
func TestGetLimit(t *testing.T) {
	x, ownerDid, _ := setupQuotaTestXrpc(t)
	did := "did:plc:alice"

	if _, code := sendGetLimit(x, ownerDid, "did="+did+"&resource=workflows"); code != http.StatusNotFound {
		t.Fatalf("expected 404 for an unset override, got %d", code)
	}

	limit := int64(7)
	if _, code := sendSetLimit(x, ownerDid, org_tangled.TempSpindleQuotaSet_Input{Did: did, Resource: "workflows", Limit: &limit}); code != http.StatusOK {
		t.Fatal("set limit failed")
	}

	w, code := sendGetLimit(x, ownerDid, "did="+did+"&resource=workflows")
	if code != http.StatusOK {
		t.Fatalf("expected 200 for a set override, got %d", code)
	}
	var out org_tangled.TempSpindleQuotaGet_Output
	if err := json.Unmarshal(w.Body.Bytes(), &out); err != nil {
		t.Fatalf("decode: %v", err)
	}
	if out.Limit == nil || out.Limit.Limit != 7 || out.Limit.Did != did || out.Limit.Resource != "workflows" {
		t.Fatalf("expected the override echoed back, got %+v", out.Limit)
	}

	unlimited := true
	if _, code := sendSetLimit(x, ownerDid, org_tangled.TempSpindleQuotaSet_Input{Did: did, Resource: "workflows", Unlimited: &unlimited}); code != http.StatusOK {
		t.Fatal("set unlimited failed")
	}
	w, code = sendGetLimit(x, ownerDid, "did="+did+"&resource=workflows")
	if code != http.StatusOK {
		t.Fatalf("expected 200 for an unlimited override, got %d", code)
	}
	out = org_tangled.TempSpindleQuotaGet_Output{}
	if err := json.Unmarshal(w.Body.Bytes(), &out); err != nil {
		t.Fatalf("decode: %v", err)
	}
	if out.Limit == nil || out.Limit.Limit != -1 {
		t.Fatalf("expected unlimited reported as -1, got %+v", out.Limit)
	}

	if _, code := sendGetLimit(x, ownerDid, "did=notadid&resource=workflows"); code != http.StatusBadRequest {
		t.Fatalf("expected 400 for a malformed did, got %d", code)
	}
	if _, code := sendGetLimit(x, ownerDid, "did="+did); code != http.StatusBadRequest {
		t.Fatalf("expected 400 for a missing resource, got %d", code)
	}
}
