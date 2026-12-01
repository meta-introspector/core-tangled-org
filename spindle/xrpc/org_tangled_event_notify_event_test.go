package xrpc

import (
	"bytes"
	"context"
	"encoding/json"
	"fmt"
	"log/slog"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"
	"time"
	"unicode/utf8"

	"github.com/bluesky-social/indigo/atproto/atcrypto"
	"github.com/bluesky-social/indigo/atproto/auth"
	"github.com/bluesky-social/indigo/atproto/identity"
	"github.com/bluesky-social/indigo/atproto/syntax"
	"github.com/golang-jwt/jwt/v5"
	"tangled.org/core/api/org_tangled"
	"tangled.org/core/spindle/config"
	"tangled.org/core/spindle/internal/repoaccess"
	"tangled.org/core/spindle/knotclient"
	"tangled.org/core/spindle/models"
	"tangled.org/core/xrpc/serviceauth"
)

const (
	notifySpindleDid = "did:web:spindle.test"
	notifyKnotDid    = syntax.DID("did:web:knot.test")
	notifyOtherKnot  = syntax.DID("did:web:other-knot.test")
	notifyRepo       = syntax.DID("did:plc:notifyrepo")
	notifyUnhosted   = syntax.DID("did:plc:noknot")
	notifyPlcIssuer  = syntax.DID("did:plc:notaknot")
)

type notifyCall struct {
	knot  knotclient.Knot
	repo  syntax.DID
	event *org_tangled.EventNotifyEvent_Input_Event
}

type fakeNotifier struct {
	calls    []notifyCall
	pipeline models.PipelineId
	report   []string
	err      error
}

func (f *fakeNotifier) NotifyKnot(_ context.Context, notice repoaccess.KnotNotice) (NotifyResult, error) {
	f.calls = append(f.calls, notifyCall{notice.Knot(), notice.Repo(), &org_tangled.EventNotifyEvent_Input_Event{EventPush: notice.Push()}})
	return NotifyResult{Pipeline: f.pipeline, Report: f.report}, f.err
}

type notifyFixture struct {
	endpoint *Xrpc
	x        *testXrpc
	ev       *fakeNotifier
	priv     atcrypto.PrivateKey
	dir      *identity.MockDirectory
}

type countingDir struct {
	identity.Directory
	did     syntax.DID
	lookups int
}

func (d *countingDir) LookupDID(ctx context.Context, did syntax.DID) (*identity.Identity, error) {
	if did == d.did {
		d.lookups++
	}
	return d.Directory.LookupDID(ctx, did)
}

func newNotifyFixture(t *testing.T) *notifyFixture {
	t.Helper()
	priv, err := atcrypto.GeneratePrivateKeyP256()
	if err != nil {
		t.Fatal(err)
	}
	pub, err := priv.PublicKey()
	if err != nil {
		t.Fatal(err)
	}
	dir := identity.NewMockDirectory()
	key := map[string]identity.VerificationMethod{"atproto": {Type: "Multikey", PublicKeyMultibase: pub.Multibase()}}
	for _, did := range []syntax.DID{notifyKnotDid, notifyOtherKnot, notifyPlcIssuer} {
		dir.Insert(identity.Identity{DID: did, Keys: key})
	}
	dir.Insert(identity.Identity{DID: notifyRepo, Services: map[string]identity.ServiceEndpoint{
		"tangled_knot": {Type: "TangledKnot", URL: "https://knot.test"},
	}})
	dir.Insert(identity.Identity{DID: notifyUnhosted})

	logger := slog.New(slog.DiscardHandler)
	ev := &fakeNotifier{}
	return &notifyFixture{
		x: &testXrpc{
			Logger:      logger,
			ServiceAuth: serviceauth.NewServiceAuth(logger, dir, notifySpindleDid),
			Knots:       knotclient.New(dir, http.DefaultClient, false),
			Events:      ev,
			audience:    notifySpindleDid,
		},
		ev:   ev,
		priv: priv,
		dir:  dir,
	}
}

func (f *notifyFixture) token(t *testing.T, iss syntax.DID, aud string, lxm syntax.NSID, ttl time.Duration) string {
	t.Helper()
	token, err := auth.SignServiceAuth(iss, aud, ttl, &lxm, f.priv)
	if err != nil {
		t.Fatal(err)
	}
	return token
}

func (f *notifyFixture) goodToken(t *testing.T) string {
	return f.token(t, notifyKnotDid, notifySpindleDid, org_tangled.EventNotifyEventNSID, time.Minute)
}

func (f *notifyFixture) post(t *testing.T, token string, body any) *httptest.ResponseRecorder {
	t.Helper()
	raw, err := json.Marshal(body)
	if err != nil {
		t.Fatal(err)
	}
	req := httptest.NewRequest(http.MethodPost, "/"+org_tangled.EventNotifyEventNSID, bytes.NewReader(raw))
	req.Header.Set("Authorization", "Bearer "+token)
	w := httptest.NewRecorder()
	if f.endpoint == nil {
		f.endpoint = f.x.configured()
	}
	f.endpoint.Access = f.x.configured().Access
	f.endpoint.Router().ServeHTTP(w, req)
	return w
}

func pushBody(repo syntax.DID) org_tangled.EventNotifyEvent_Input {
	actor := "did:plc:pusher"
	return org_tangled.EventNotifyEvent_Input{
		Repo: repo.String(),
		Event: &org_tangled.EventNotifyEvent_Input_Event{EventPush: &org_tangled.EventPush{
			Repo:        repo.String(),
			Ref:         "refs/heads/main",
			OldSha:      strings.Repeat("1", 40),
			NewSha:      strings.Repeat("2", 40),
			Actor:       &actor,
			PushOptions: []string{"skip-ci"},
		}},
	}
}

func TestNotifyEventPassesPushToTheSpindle(t *testing.T) {
	f := newNotifyFixture(t)
	f.ev.pipeline = "3kabc"

	w := f.post(t, f.goodToken(t), pushBody(notifyRepo))
	if w.Code != http.StatusOK {
		t.Fatalf("status = %d: %s", w.Code, w.Body.String())
	}
	var out org_tangled.EventNotifyEvent_Output
	if err := json.Unmarshal(w.Body.Bytes(), &out); err != nil || out.Ci == nil || len(out.Ci.Pipelines) != 1 || out.Ci.Pipelines[0] != string(f.ev.pipeline) {
		t.Fatalf("body = %s (err %v), want the pipeline id", w.Body.String(), err)
	}

	if len(f.ev.calls) != 1 {
		t.Fatalf("notifier called %d times, want 1", len(f.ev.calls))
	}
	call := f.ev.calls[0]
	if call.knot.Did != notifyKnotDid || call.knot.Host != "knot.test" || call.repo != notifyRepo {
		t.Errorf("call = %+v, want knot.test hosting %s", call, notifyRepo)
	}
	push := call.event.EventPush
	if push == nil || push.Actor == nil || *push.Actor != "did:plc:pusher" || len(push.PushOptions) != 1 || push.PushOptions[0] != "skip-ci" {
		t.Errorf("event = %+v, want the actor and push options to arrive", push)
	}
}

func TestNotifyEventAnswersAnObjectWithoutAPipeline(t *testing.T) {
	f := newNotifyFixture(t)
	f.x.Config = &config.Config{Server: config.Server{LogsAddr: "logs.spindle.test:3333"}}
	w := f.post(t, f.goodToken(t), pushBody(notifyRepo))
	if w.Code != http.StatusOK || strings.TrimSpace(w.Body.String()) != "{}" {
		t.Fatalf("got %d %q, want 200 {}", w.Code, w.Body.String())
	}
}

func TestNotifyEventTellsThePusherHowToFollowTheLogs(t *testing.T) {
	f := newNotifyFixture(t)
	f.ev.pipeline = "3kabc"
	f.x.Config = &config.Config{Server: config.Server{LogsAddr: "logs.spindle.test:3333"}}

	w := f.post(t, f.goodToken(t), pushBody(notifyRepo))
	var out org_tangled.EventNotifyEvent_Output
	if err := json.Unmarshal(w.Body.Bytes(), &out); err != nil || out.Ci == nil || out.Ci.Message == nil {
		t.Fatalf("body = %s (err %v), want a message", w.Body.String(), err)
	}
	want := "-> Browse CI logs in your terminal:\n   ssh -t -p 3333 logs.spindle.test " + notifyRepo.String() + " " + strings.Repeat("2", 40)
	if *out.Ci.Message != want {
		t.Errorf("message = %q, want %q", *out.Ci.Message, want)
	}
}

func TestNotifyEventSaysNothingWithoutALogsAddr(t *testing.T) {
	f := newNotifyFixture(t)
	f.ev.pipeline = "3kabc"
	f.x.Config = &config.Config{}

	w := f.post(t, f.goodToken(t), pushBody(notifyRepo))
	var out org_tangled.EventNotifyEvent_Output
	if err := json.Unmarshal(w.Body.Bytes(), &out); err != nil || out.Ci == nil || len(out.Ci.Pipelines) != 1 || out.Ci.Message != nil {
		t.Fatalf("body = %s (err %v), want a pipeline and no message", w.Body.String(), err)
	}
}

// pull requests come from the firehose, so a knot has no business sending one
func TestNotifyEventRejectsPullRequests(t *testing.T) {
	f := newNotifyFixture(t)
	body := map[string]any{
		"repo":  notifyRepo.String(),
		"event": map[string]any{"$type": org_tangled.EventPullRequestNSID},
	}
	w := f.post(t, f.goodToken(t), body)
	if w.Code != http.StatusBadRequest {
		t.Fatalf("got %d %q, want 400", w.Code, w.Body.String())
	}
	if len(f.ev.calls) != 0 {
		t.Errorf("calls = %+v, want none", f.ev.calls)
	}
}

func TestNotifyEventAnswers503WhenTheSpindleIsBusy(t *testing.T) {
	f := newNotifyFixture(t)
	f.ev.err = fmt.Errorf("pushing: %w", ErrNotifyBusy)
	w := f.post(t, f.goodToken(t), pushBody(notifyRepo))
	if w.Code != http.StatusServiceUnavailable {
		t.Fatalf("status = %d, want 503: %s", w.Code, w.Body.String())
	}
}

func TestNotifyEventRefusals(t *testing.T) {
	f := newNotifyFixture(t)
	mismatched := pushBody(notifyRepo)
	mismatched.Event.EventPush.Repo = "did:plc:another"
	anonymous := pushBody(notifyRepo)
	anonymous.Event.EventPush.Actor = nil
	notADid := pushBody(notifyRepo)
	notADid.Event.EventPush.Actor = new(string)
	*notADid.Event.EventPush.Actor = "not-a-did"
	oversized := pushBody(notifyRepo)
	oversized.Event.EventPush.PushOptions = []string{strings.Repeat("x", maxBodyBytes)}

	cases := []struct {
		name   string
		token  string
		body   any
		status int
	}{
		{"garbage token", "not-a-jwt", pushBody(notifyRepo), http.StatusForbidden},
		{"audience is another service", f.token(t, notifyKnotDid, "did:web:elsewhere.test", org_tangled.EventNotifyEventNSID, time.Minute), pushBody(notifyRepo), http.StatusForbidden},
		{"token minted for another method", f.token(t, notifyKnotDid, notifySpindleDid, org_tangled.SecretAddSecretNSID, time.Minute), pushBody(notifyRepo), http.StatusForbidden},
		{"expired token", f.token(t, notifyKnotDid, notifySpindleDid, org_tangled.EventNotifyEventNSID, -time.Minute), pushBody(notifyRepo), http.StatusForbidden},
		{"issuer is not the repo's knot", f.token(t, notifyOtherKnot, notifySpindleDid, org_tangled.EventNotifyEventNSID, time.Minute), pushBody(notifyRepo), http.StatusNotFound},
		{"issuer is not a did:web", f.token(t, notifyPlcIssuer, notifySpindleDid, org_tangled.EventNotifyEventNSID, time.Minute), pushBody(notifyRepo), http.StatusNotFound},
		{"repo has no knot yet", f.goodToken(t), pushBody(notifyUnhosted), http.StatusNotFound},
		{"event names another repo", f.goodToken(t), mismatched, http.StatusBadRequest},
		{"push names no actor", f.goodToken(t), anonymous, http.StatusBadRequest},
		{"actor is not a did", f.goodToken(t), notADid, http.StatusBadRequest},
		{"body past the size cap", f.goodToken(t), oversized, http.StatusBadRequest},
		{"repo is not a did", f.goodToken(t), map[string]any{"repo": "nope", "event": map[string]any{}}, http.StatusBadRequest},
		{"event type is unknown", f.goodToken(t), map[string]any{"repo": notifyRepo, "event": map[string]any{"$type": "org.tangled.event.other"}}, http.StatusBadRequest},
	}
	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			w := f.post(t, tc.token, tc.body)
			if w.Code != tc.status {
				t.Errorf("status = %d, want %d: %s", w.Code, tc.status, w.Body.String())
			}
			if !strings.Contains(w.Body.String(), `"error"`) {
				t.Errorf("body %q has no xrpc error", w.Body.String())
			}
		})
	}
	if len(f.ev.calls) != 0 {
		t.Errorf("refused requests reached the notifier: %+v", f.ev.calls)
	}
}

func TestNotifyEventRefusesAReplayedToken(t *testing.T) {
	f := newNotifyFixture(t)
	token := f.goodToken(t)

	if w := f.post(t, token, pushBody(notifyRepo)); w.Code != http.StatusOK {
		t.Fatalf("first use = %d: %s", w.Code, w.Body.String())
	}
	if w := f.post(t, token, pushBody(notifyRepo)); w.Code != http.StatusForbidden {
		t.Fatalf("replay = %d, want 403: %s", w.Code, w.Body.String())
	}
	if len(f.ev.calls) != 1 {
		t.Errorf("notifier called %d times, want 1", len(f.ev.calls))
	}
	if w := f.post(t, f.goodToken(t), pushBody(notifyRepo)); w.Code != http.StatusOK {
		t.Errorf("a fresh token = %d, want 200: %s", w.Code, w.Body.String())
	}
}

func TestNotifyEventRefusesTokensItCannotTrack(t *testing.T) {
	f := newNotifyFixture(t)
	signed := func(claims jwt.MapClaims) string {
		t.Helper()
		claims["iss"] = notifyKnotDid.String()
		claims["aud"] = notifySpindleDid
		claims["lxm"] = org_tangled.EventNotifyEventNSID
		token, err := jwt.NewWithClaims(jwt.GetSigningMethod("ES256"), claims).SignedString(f.priv)
		if err != nil {
			t.Fatal(err)
		}
		return token
	}
	soon := time.Now().Add(time.Minute).Unix()
	for name, token := range map[string]string{
		"no jti":         signed(jwt.MapClaims{"exp": soon}),
		"outlives cache": signed(jwt.MapClaims{"exp": time.Now().Add(time.Hour).Unix(), "jti": "long"}),
	} {
		if w := f.post(t, token, pushBody(notifyRepo)); w.Code != http.StatusForbidden {
			t.Errorf("%s: status = %d, want 403: %s", name, w.Code, w.Body.String())
		}
	}
	if len(f.ev.calls) != 0 {
		t.Errorf("untrackable tokens reached the notifier: %+v", f.ev.calls)
	}
}

type movedDir struct {
	identity.Directory
	moved identity.Identity
	stale *identity.Identity
}

func (d *movedDir) LookupDID(ctx context.Context, did syntax.DID) (*identity.Identity, error) {
	if did == d.moved.DID {
		return d.stale, nil
	}
	return d.Directory.LookupDID(ctx, did)
}

func (d *movedDir) Purge(context.Context, syntax.AtIdentifier) error {
	d.stale = &d.moved
	return nil
}

func TestNotifyEventFromTheKnotARepoMovedToDropsTheStaleDocument(t *testing.T) {
	f := newNotifyFixture(t)
	old, err := f.dir.LookupDID(context.Background(), notifyRepo)
	if err != nil {
		t.Fatal(err)
	}
	moved := identity.Identity{DID: notifyRepo, Services: map[string]identity.ServiceEndpoint{
		"tangled_knot": {Type: "TangledKnot", URL: "https://other-knot.test"},
	}}
	f.x.Knots = knotclient.New(&movedDir{Directory: f.dir, moved: moved, stale: old}, http.DefaultClient, false)

	token := f.token(t, notifyOtherKnot, notifySpindleDid, org_tangled.EventNotifyEventNSID, time.Minute)
	if w := f.post(t, token, pushBody(notifyRepo)); w.Code != http.StatusOK {
		t.Fatalf("status = %d, want 200 from the knot the document now names: %s", w.Code, w.Body.String())
	}
	if len(f.ev.calls) != 1 || f.ev.calls[0].knot.Did != notifyOtherKnot {
		t.Fatalf("calls = %+v, want one for %s", f.ev.calls, notifyOtherKnot)
	}
}

func TestNotifyEventFromANonKnotIssuerResolvesNothing(t *testing.T) {
	f := newNotifyFixture(t)
	repoLookups := &countingDir{Directory: f.dir, did: notifyRepo}
	f.x.Knots = knotclient.New(repoLookups, http.DefaultClient, false)

	token := f.token(t, notifyPlcIssuer, notifySpindleDid, org_tangled.EventNotifyEventNSID, time.Minute)
	if w := f.post(t, token, pushBody(notifyRepo)); w.Code != http.StatusNotFound {
		t.Fatalf("status = %d, want 404: %s", w.Code, w.Body.String())
	}
	if repoLookups.lookups != 0 {
		t.Fatalf("%d lookups of the named repo for an issuer that can't be a knot, want none", repoLookups.lookups)
	}
}

func (f *notifyFixture) message(t *testing.T) *string {
	t.Helper()
	w := f.post(t, f.goodToken(t), pushBody(notifyRepo))
	var out org_tangled.EventNotifyEvent_Output
	if err := json.Unmarshal(w.Body.Bytes(), &out); err != nil || w.Code != http.StatusOK {
		t.Fatalf("status = %d, body = %s (err %v)", w.Code, w.Body.String(), err)
	}
	if out.Ci == nil {
		return nil
	}
	return out.Ci.Message
}

func TestNotifyEventSendsTheReportWithoutAPipeline(t *testing.T) {
	f := newNotifyFixture(t)
	f.x.Config = &config.Config{Server: config.Server{LogsAddr: "logs.spindle.test:3333"}}
	f.ev.report = []string{"error: ci.yml: missing engine", "no pipelines to compile"}

	w := f.post(t, f.goodToken(t), pushBody(notifyRepo))
	var out org_tangled.EventNotifyEvent_Output
	if err := json.Unmarshal(w.Body.Bytes(), &out); err != nil || out.Ci == nil || out.Ci.Message == nil {
		t.Fatalf("body = %s (err %v), want a message", w.Body.String(), err)
	}
	if want := "error: ci.yml: missing engine\nno pipelines to compile"; *out.Ci.Message != want {
		t.Errorf("message = %q, want %q", *out.Ci.Message, want)
	}
	if len(out.Ci.Pipelines) != 0 {
		t.Errorf("pipelines = %v, want none", out.Ci.Pipelines)
	}
}

func TestNotifyEventPutsTheReportBeforeTheLogsHint(t *testing.T) {
	f := newNotifyFixture(t)
	f.ev.pipeline = "3kabc"
	f.x.Config = &config.Config{Server: config.Server{LogsAddr: "logs.spindle.test:3333"}}
	f.ev.report = []string{"warning: ci.yml: invalid configuration: when[0] listens for push without branch or tag and won't match any ref"}

	got := f.message(t)
	if got == nil {
		t.Fatal("no message")
	}
	lines := strings.Split(*got, "\n")
	if len(lines) != 3 || !strings.HasPrefix(lines[0], "warning: ci.yml") || lines[1] != "-> Browse CI logs in your terminal:" {
		t.Errorf("message = %q, want the warning, then the logs hint", *got)
	}
}

func TestNotifyEventSendsTheReportWithoutALogsAddr(t *testing.T) {
	f := newNotifyFixture(t)
	f.ev.pipeline = "3kabc"
	f.ev.report = []string{"pipeline compiled with no diagnostics"}

	if got := f.message(t); got == nil || *got != "pipeline compiled with no diagnostics" {
		t.Errorf("message = %v, want the report alone", got)
	}
}

func TestNotifyMessageStaysWithinWhatTheKnotPrints(t *testing.T) {
	push := &org_tangled.EventPush{Repo: notifyRepo.String(), NewSha: strings.Repeat("2", 40)}
	const logs = "logs.spindle.test:3333"
	many := make([]string, 30)
	for i := range many {
		many[i] = fmt.Sprintf("error: w%d.yml: broken", i)
	}
	wide := []string{strings.Repeat("é", 800), "error: second.yml: broken", "error: third.yml: broken"}

	tests := []struct {
		name     string
		pipeline models.PipelineId
		report   []string
		want     string
	}{
		{"nothing to say", "", nil, ""},
		{"a few lines keep every one", "3k", []string{"a", "b"}, "a\nb\n-> Browse CI logs in your terminal:\n   ssh -t -p 3333 logs.spindle.test " + notifyRepo.String() + " " + strings.Repeat("2", 40)},
		{"extra lines are counted", "", many, "error: w0.yml: broken\nerror: w1.yml: broken\nerror: w2.yml: broken\nerror: w3.yml: broken\nerror: w4.yml: broken\nerror: w5.yml: broken\nerror: w6.yml: broken\nerror: w7.yml: broken\nerror: w8.yml: broken\n... 21 more not shown"},
		{"only the first line of a diagnostic is kept", "", []string{"error: ci.yml: [2:5] bad key\n   1 | engine\n>  2 | when"}, "error: ci.yml: [2:5] bad key"},
	}
	for _, tt := range tests {
		t.Run(tt.name, func(t *testing.T) {
			got := notifyMessage(logs, push, NotifyResult{Pipeline: tt.pipeline, Report: tt.report})
			switch {
			case tt.want == "" && got != nil:
				t.Fatalf("message = %q, want none", *got)
			case tt.want != "" && (got == nil || *got != tt.want):
				t.Fatalf("message = %v, want %q", got, tt.want)
			}
		})
	}

	t.Run("a wide report gives way to the hint and stays in bytes", func(t *testing.T) {
		got := notifyMessage(logs, push, NotifyResult{Pipeline: "3k", Report: wide})
		if got == nil || len(*got) > notifyMessageBytes || strings.Count(*got, "\n")+1 > notifyMessageLines {
			t.Fatalf("message = %v, want at most %d bytes and %d lines", got, notifyMessageBytes, notifyMessageLines)
		}
		if !strings.Contains(*got, "ssh -t -p 3333 logs.spindle.test") || !utf8.ValidString(*got) {
			t.Errorf("message = %q, want the logs hint and valid utf-8", *got)
		}
		if !strings.Contains(*got, "... 2 more not shown") {
			t.Errorf("message = %q, want the omitted note", *got)
		}
	})
}

func TestKnotDocumentWithItsOwnServiceCanNotify(t *testing.T) {
	f := newNotifyFixture(t)
	pub, err := f.priv.PublicKey()
	if err != nil {
		t.Fatal(err)
	}
	raw := fmt.Sprintf(`{"id":%q,"verificationMethod":[{"id":%q,"type":"Multikey","controller":%q,"publicKeyMultibase":%q}],"service":[{"id":"#tangled_knot","type":"TangledKnot","serviceEndpoint":"https://knot.test"},{"id":"#atproto_pds","type":"AtprotoPersonalDataServer","serviceEndpoint":"https://knot.test"}]}`, notifyKnotDid, notifyKnotDid.String()+"#atproto", notifyKnotDid, pub.Multibase())
	var doc identity.DIDDocument
	if err := json.Unmarshal([]byte(raw), &doc); err != nil {
		t.Fatal(err)
	}
	f.dir.Insert(identity.ParseIdentity(&doc))
	if w := f.post(t, f.goodToken(t), pushBody(notifyRepo)); w.Code != http.StatusOK || len(f.ev.calls) != 1 {
		t.Fatalf("hosting knot couldn't notify: %d %s (%d dispatches)", w.Code, w.Body.String(), len(f.ev.calls))
	}
}
