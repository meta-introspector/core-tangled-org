package xrpc

import (
	"database/sql"
	"encoding/json"
	"errors"
	"fmt"
	"net/http"

	"github.com/bluesky-social/indigo/atproto/syntax"

	"tangled.org/core/api/tangled"
	xrpcerr "tangled.org/core/xrpc/errors"
	"tangled.org/core/xrpc/serviceauth"
)

func (x *Xrpc) TriggerPipeline(w http.ResponseWriter, r *http.Request) {
	l := x.Logger
	fail := func(e xrpcerr.XrpcError) {
		l.ErrorContext(r.Context(), "failed", "kind", e.Tag, "error", e.Message)
		writeRepoRequestError(w, e)
	}
	l.DebugContext(r.Context(), "trigger pipeline")

	var input tangled.CiTriggerPipeline_Input
	if err := json.NewDecoder(r.Body).Decode(&input); err != nil {
		fail(xrpcerr.GenericError(err))
		return
	}

	repoDid, xerr, ok := x.resolveOwnedRepo(r, input.Repo)
	if !ok {
		fail(xerr)
		return
	}

	var sha string
	ref := ""
	var sourceRepo syntax.DID
	var pull PullContext
	var inputs []*tangled.Pipeline_Pair

	switch {
	case input.Trigger == nil:
		fail(xrpcerr.GenericError(fmt.Errorf("trigger is required")))
		return

	case input.Trigger.CiTrigger_Manual != nil:
		manual := input.Trigger.CiTrigger_Manual
		sha = manual.Sha
		if manual.Ref != nil {
			ref = *manual.Ref
		}
		parsed, err := parseOptionalDID("sourceRepo", manual.SourceRepo)
		if err != nil {
			fail(xrpcerr.GenericError(err))
			return
		}
		sourceRepo = parsed
		inputs = ciTriggerPairsToPipelinePairs(manual.Inputs)

	case input.Trigger.CiTrigger_PullRequest != nil:
		pr := input.Trigger.CiTrigger_PullRequest
		sha = pr.SourceSha
		parsed, err := parseOptionalDID("sourceRepo", pr.SourceRepo)
		if err != nil {
			fail(xrpcerr.GenericError(err))
			return
		}
		sourceRepo = parsed

		if pr.TargetBranch == "" {
			fail(xrpcerr.GenericError(fmt.Errorf("pull request trigger targetBranch is required")))
			return
		}

		var pullAt syntax.ATURI
		if pr.Pull != nil {
			var err error
			pullAt, err = syntax.ParseATURI(*pr.Pull)
			if err != nil {
				fail(xrpcerr.InvalidRepoError(*pr.Pull))
				return
			}
		}
		sourceBranch := ""
		if pr.SourceBranch != nil {
			sourceBranch = *pr.SourceBranch
		}
		pull = PullContext{
			IsPullRequest: true,
			Pull:          pullAt,
			SourceBranch:  sourceBranch,
			TargetBranch:  pr.TargetBranch,
		}

	default:
		fail(xrpcerr.GenericError(fmt.Errorf("unsupported trigger variant")))
		return
	}

	if err := requireSha(sha); err != nil {
		fail(invalidRequest(err))
		return
	}

	attribution, ok := serviceauth.Attribution(r)
	if !ok {
		fail(xrpcerr.MissingActorDidError)
		return
	}

	pipelineAt, err := x.Trigger.TriggerManual(r.Context(), attribution, repoDid, sha, ref, input.Workflows, sourceRepo, pull, inputs)
	if errors.Is(err, ErrOwnerPaused) {
		writeError(w, xrpcerr.XrpcError{Tag: "OwnerPaused", Message: err.Error()}, http.StatusForbidden)
		return
	}
	if errors.Is(err, ErrNoMatchingWorkflows) {
		fail(xrpcerr.GenericError(err))
		return
	}
	if err != nil {
		fail(xrpcerr.GenericError(fmt.Errorf("failed to trigger pipeline: %w", err)))
		return
	}

	if err := writeJson(w, http.StatusOK, tangled.CiTriggerPipeline_Output{
		Pipeline: pipelineAt.String(),
	}); err != nil {
		l.ErrorContext(r.Context(), "failed to write response", "err", err)
	}
}

func parseOptionalDID(field string, value *string) (syntax.DID, error) {
	if value == nil || *value == "" {
		return "", nil
	}
	did, err := syntax.ParseDID(*value)
	if err != nil {
		return "", fmt.Errorf("invalid %s DID %q: %w", field, *value, err)
	}
	return did, nil
}

func ciTriggerPairsToPipelinePairs(inputs []*tangled.CiTrigger_Pair) []*tangled.Pipeline_Pair {
	if len(inputs) == 0 {
		return nil
	}
	pairs := make([]*tangled.Pipeline_Pair, 0, len(inputs))
	for _, input := range inputs {
		if input == nil {
			continue
		}
		pairs = append(pairs, &tangled.Pipeline_Pair{
			Key:   input.Key,
			Value: input.Value,
		})
	}
	return pairs
}

func (x *Xrpc) resolveOwnedRepo(r *http.Request, repoDidStr string) (syntax.DID, xrpcerr.XrpcError, bool) {
	repoDid, xerr, ok := repoDidOf(repoDidStr)
	if !ok {
		return "", xerr, false
	}

	if xerr, ok := x.authorizeRepoPrincipal(r, repoDid, x.pushCheck); !ok {
		return "", xerr, false
	}

	return repoDid, xrpcerr.XrpcError{}, true
}

func writeKnownRepoError(w http.ResponseWriter, xerr xrpcerr.XrpcError) {
	status := http.StatusInternalServerError
	switch xerr.Tag {
	case "InvalidRequest":
		status = http.StatusBadRequest
	case "RepoNotFound":
		status = http.StatusNotFound
	}
	writeError(w, xerr, status)
}

func (x *Xrpc) resolveKnownRepoDid(repoDidStr string) (syntax.DID, xrpcerr.XrpcError, bool) {
	repoDid, xerr, ok := repoDidOf(repoDidStr)
	if !ok {
		return "", xerr, false
	}

	if _, err := x.Db.GetRepoByDid(repoDid); err != nil {
		if errors.Is(err, sql.ErrNoRows) {
			return "", xrpcerr.RepoNotFoundError, false
		}
		return "", xrpcerr.GenericError(err), false
	}

	return repoDid, xrpcerr.XrpcError{}, true
}
