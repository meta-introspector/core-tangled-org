package xrpc

import (
	"encoding/json"
	"errors"
	"fmt"
	"net"
	"net/http"
	"strings"
	"time"
	"unicode/utf8"

	"github.com/bluesky-social/indigo/atproto/syntax"
	"github.com/golang-jwt/jwt/v5"
	"github.com/hashicorp/golang-lru/v2/expirable"
	"tangled.org/core/api/org_tangled"
	"tangled.org/core/spindle/knotclient"
	"tangled.org/core/workflow"
	xrpcerr "tangled.org/core/xrpc/errors"
	"tangled.org/core/xrpc/serviceauth"
)

const (
	// knots mint 60s tokens, anything that outlives the cache could be replayed after it forgot
	notifyTokenMaxLife = 5 * time.Minute
	notifyReplayMax    = 1 << 16
)

func (x *Xrpc) seenNotifyTokens() *expirable.LRU[string, struct{}] {
	x.replayOnce.Do(func() {
		x.replay = expirable.NewLRU[string, struct{}](notifyReplayMax, nil, notifyTokenMaxLife)
	})
	return x.replay
}

// false when the jti was seen before
func (x *Xrpc) claimNotifyToken(jti string) bool {
	seen := x.seenNotifyTokens()
	x.replayMu.Lock()
	defer x.replayMu.Unlock()
	if seen.Contains(jti) {
		return false
	}
	seen.Add(jti, struct{}{})
	return true
}

// the signature is already checked, so this only reads the claims back
func claimJTI(r *http.Request) (string, error) {
	token := strings.TrimPrefix(r.Header.Get("Authorization"), "Bearer ")
	claims := jwt.MapClaims{}
	if _, _, err := jwt.NewParser().ParseUnverified(token, claims); err != nil {
		return "", err
	}
	jti, _ := claims["jti"].(string)
	if jti == "" {
		return "", errors.New("token has no jti")
	}
	exp, err := claims.GetExpirationTime()
	if err != nil || exp == nil || time.Until(exp.Time) > notifyTokenMaxLife {
		return "", errors.New("token lives too long to track")
	}
	return jti, nil
}

// service auth already checked aud, lxm and exp, so only the issuer is checked here
func (x *Xrpc) handleOrgTangledEventNotifyEvent(w http.ResponseWriter, r *http.Request) {
	var input org_tangled.EventNotifyEvent_Input
	if err := json.NewDecoder(r.Body).Decode(&input); err != nil {
		writeError(w, invalidRequest(err), http.StatusBadRequest)
		return
	}
	repo, xerr, ok := repoDidOf(input.Repo)
	if !ok {
		writeRepoRequestError(w, xerr)
		return
	}
	if input.Event == nil || (input.Event.EventPush == nil && input.Event.CiTriggerManual == nil) {
		writeError(w, invalidRequest(errors.New("event is not a push or manual trigger")), http.StatusBadRequest)
		return
	}
	// a manual trigger comes from a user, so it takes the user auth path instead of the knot's
	if manual := input.Event.CiTriggerManual; manual != nil {
		x.refuseBanned(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
			x.notifyManual(w, r, input.Repo, manual)
		})).ServeHTTP(w, r)
		return
	}
	if push := input.Event.EventPush; push != nil {
		if push.Repo != input.Repo {
			writeError(w, invalidRequest(errors.New("event names another repo than the request")), http.StatusBadRequest)
			return
		}
		// optional in the lexicon because old pipeline records lack it, but a knot always knows who pushed
		if push.Actor == nil {
			writeError(w, invalidRequest(errors.New("push event names no actor")), http.StatusBadRequest)
			return
		}
		if _, err := syntax.ParseDID(*push.Actor); err != nil {
			writeError(w, invalidRequest(fmt.Errorf("actor: %w", err)), http.StatusBadRequest)
			return
		}
	}

	issuer, _ := r.Context().Value(ActorDid).(syntax.DID)
	if issuer.Method() != "web" {
		x.Logger.Warn("refusing event from an issuer that isn't a knot", "issuer", issuer)
		writeError(w, xrpcerr.AuthError(fmt.Errorf("%s is not a knot", issuer)), http.StatusForbidden)
		return
	}
	knot, err := x.Knots.KnotOf(r.Context(), repo)
	if err == nil && issuer != knot.Did {
		knot, err = x.Knots.KnotOfFresh(r.Context(), repo)
	}
	if err != nil {
		x.Logger.Warn("cannot find the knot of a notified repo", "repo", repo, "err", err)
		// 503 lets the knot retry, while a 4xx makes it drop the event
		if errors.Is(err, knotclient.ErrNoKnot) {
			writeError(w, xrpcerr.GenericError(err), http.StatusServiceUnavailable)
			return
		}
		writeError(w, xrpcerr.GenericError(err), http.StatusInternalServerError)
		return
	}
	if issuer != knot.Did {
		x.Logger.Warn("refusing event from a knot that does not host the repo", "repo", repo, "issuer", issuer, "knot", knot.Did)
		writeError(w, xrpcerr.AuthError(fmt.Errorf("%s does not host %s", issuer, repo)), http.StatusForbidden)
		return
	}

	jti, err := claimJTI(r)
	if err != nil {
		writeError(w, xrpcerr.AuthError(err), http.StatusForbidden)
		return
	}
	// a replay would redo the sync and fire the webhook again
	if !x.claimNotifyToken(jti) {
		writeError(w, xrpcerr.AuthError(errors.New("token was already used")), http.StatusForbidden)
		return
	}

	result, err := x.Events.NotifyEvent(r.Context(), knot, repo, input.Event)
	if errors.Is(err, ErrNotifyBusy) {
		writeError(w, xrpcerr.GenericError(err), http.StatusServiceUnavailable)
		return
	}
	var coded interface{ HTTPStatus() int }
	if errors.As(err, &coded) {
		writeError(w, xrpcerr.GenericError(err), coded.HTTPStatus())
		return
	}
	if err != nil {
		writeError(w, xrpcerr.GenericError(err), http.StatusInternalServerError)
		return
	}
	logsAddr := ""
	if x.Config != nil {
		logsAddr = x.Config.Server.LogsAddr
	}
	var out org_tangled.EventNotifyEvent_Output
	message := notifyMessage(logsAddr, input.Event.EventPush, result)
	if result.Pipeline != "" || message != nil {
		out.Ci = &org_tangled.EventNotifyEvent_CiOutput{Message: message}
	}
	if result.Pipeline != "" {
		out.Ci.Pipelines = []string{result.Pipeline.String()}
	}
	x.writeResponse(w, r, http.StatusOK, out)
}

const (
	// the lexicon caps the message at 1000 bytes and the knot prints 10 lines of it
	notifyMessageBytes = 1000
	notifyMessageLines = 10
	// room for the note that says how many report lines were left out
	notifyOmittedBytes = 32
)

func logsHint(logsAddr string, push *org_tangled.EventPush) []string {
	host, port, err := net.SplitHostPort(logsAddr)
	if err != nil {
		return nil
	}
	return []string{
		"-> Browse CI logs in your terminal:",
		fmt.Sprintf("   ssh -t -p %s %s %s %s", port, host, push.Repo, push.NewSha),
	}
}

// the report gives way to the logs hint when the two don't fit
func notifyMessage(logsAddr string, push *org_tangled.EventPush, result NotifyResult) *string {
	var hint []string
	if result.Pipeline != "" {
		hint = logsHint(logsAddr, push)
	}
	room := notifyMessageBytes - len(strings.Join(hint, "\n"))
	lines := append(boundReport(result.Report, notifyMessageLines-len(hint), room-1), hint...)
	if len(lines) == 0 {
		return nil
	}
	message := strings.Join(lines, "\n")
	return &message
}

// yaml parse errors include multi-line source excerpts that would burn the line budget
func boundReport(report []string, maxLines, maxBytes int) []string {
	if len(report) == 0 || maxLines <= 0 || maxBytes <= 0 {
		return nil
	}
	lines := make([]string, len(report))
	for i, entry := range report {
		first, _, _ := strings.Cut(entry, "\n")
		lines[i] = clipBytes(first, maxBytes-notifyOmittedBytes)
	}
	if fitting(lines, maxLines, maxBytes) == len(lines) {
		return lines
	}
	kept := fitting(lines, maxLines-1, maxBytes-notifyOmittedBytes)
	omitted := fmt.Sprintf("... %d more not shown", len(lines)-kept)
	if len(omitted) > maxBytes {
		return nil
	}
	return append(lines[:kept:kept], omitted)
}

func fitting(lines []string, maxLines, maxBytes int) int {
	used := 0
	for i, line := range lines {
		used += len(line)
		if i > 0 {
			used++
		}
		if i >= maxLines || used > maxBytes {
			return i
		}
	}
	return len(lines)
}

func clipBytes(s string, n int) string {
	if len(s) <= n {
		return s
	}
	n = max(n, 0)
	for n > 0 && !utf8.RuneStart(s[n]) {
		n--
	}
	return s[:n]
}

func (x *Xrpc) notifyManual(w http.ResponseWriter, r *http.Request, repo string, manual *org_tangled.CiTriggerManual) {
	repoDid, xerr, ok := x.resolveOwnedRepo(r, repo)
	if !ok {
		writeRepoRequestError(w, xerr)
		return
	}
	// the trigger names a repo of its own and a mismatch would run one repo under another's auth
	if manual.Repo != repo {
		writeRepoRequestError(w, invalidRequest(fmt.Errorf("manual trigger repo %q does not match repo %q", manual.Repo, repo)))
		return
	}
	if err := requireSha(manual.Commit); err != nil {
		writeRepoRequestError(w, invalidRequest(err))
		return
	}
	attribution, ok := serviceauth.Attribution(r, repoDid)
	if !ok {
		writeRepoRequestError(w, xrpcerr.MissingActorDidError)
		return
	}
	ref := ""
	if manual.Ref != nil {
		ref = *manual.Ref
	}
	var inputs []*workflow.TriggerPair
	for _, input := range manual.Inputs {
		if input != nil {
			inputs = append(inputs, &workflow.TriggerPair{Key: input.Key, Value: input.Value})
		}
	}

	pipeline, err := x.Trigger.TriggerManual(r.Context(), attribution, repoDid, manual.Commit, ref, manual.Workflows, inputs)
	switch {
	case errors.Is(err, ErrOwnerPaused):
		writeOwnerPaused(w)
		return
	case errors.Is(err, ErrNoMatchingWorkflows):
		writeRepoRequestError(w, invalidRequest(err))
		return
	case err != nil:
		writeRepoRequestError(w, xrpcerr.GenericError(fmt.Errorf("failed to trigger pipeline: %w", err)))
		return
	}
	x.writeResponse(w, r, http.StatusOK, org_tangled.EventNotifyEvent_Output{
		Ci: &org_tangled.EventNotifyEvent_CiOutput{Pipelines: []string{pipeline.String()}},
	})
}
