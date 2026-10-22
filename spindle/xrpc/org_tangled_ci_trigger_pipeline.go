package xrpc

import (
	"encoding/json"
	"errors"
	"fmt"
	"net/http"

	"github.com/bluesky-social/indigo/atproto/syntax"

	"tangled.org/core/api/org_tangled"
	"tangled.org/core/workflow"
	xrpcerr "tangled.org/core/xrpc/errors"
	"tangled.org/core/xrpc/serviceauth"
)

func (x *Xrpc) handleOrgTangledCiTriggerPipeline(w http.ResponseWriter, r *http.Request) {
	l := x.Logger
	fail := func(e xrpcerr.XrpcError) {
		l.ErrorContext(r.Context(), "failed", "kind", e.Tag, "error", e.Message)
		writeRepoRequestError(w, e)
	}
	l.DebugContext(r.Context(), "trigger pipeline")

	var input org_tangled.CiTriggerPipeline_Input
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
	var inputs []*workflow.TriggerPair

	switch {
	case input.Trigger == nil:
		fail(xrpcerr.GenericError(fmt.Errorf("trigger is required")))
		return

	case input.Trigger.CiTriggerManual != nil:
		manual := input.Trigger.CiTriggerManual
		// the trigger names a repo of its own and a mismatch would run one repo under another's auth
		if manual.Repo != input.Repo {
			fail(invalidRequest(fmt.Errorf("manual trigger repo %q does not match repo %q", manual.Repo, input.Repo)))
			return
		}
		sha = manual.Commit
		if manual.Ref != nil {
			ref = *manual.Ref
		}
		inputs = manualPairsToPipelinePairs(manual.Inputs)

	case input.Trigger.EventPullRequest != nil:
		pr := input.Trigger.EventPullRequest
		sha = deref(pr.SourceSha)
		parsed, err := parseOptionalDID("sourceRepo", pr.SourceRepo)
		if err != nil {
			fail(xrpcerr.GenericError(err))
			return
		}
		sourceRepo = parsed

		if deref(pr.TargetBranch) == "" {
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
		pull = PullContext{
			IsPullRequest: true,
			Pull:          pullAt,
			SourceBranch:  deref(pr.SourceBranch),
			TargetBranch:  deref(pr.TargetBranch),
		}

	default:
		fail(xrpcerr.GenericError(fmt.Errorf("unsupported trigger variant")))
		return
	}

	if err := requireSha(sha); err != nil {
		fail(invalidRequest(err))
		return
	}

	attribution, ok := serviceauth.Attribution(r, repoDid)
	if !ok {
		fail(xrpcerr.MissingActorDidError)
		return
	}

	pipelineId, err := x.Trigger.TriggerManual(r.Context(), attribution, repoDid, sha, ref, input.Workflows, sourceRepo, pull, inputs)
	if errors.Is(err, ErrOwnerPaused) {
		writeOwnerPaused(w)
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

	if err := writeJson(w, http.StatusOK, org_tangled.CiTriggerPipeline_Output{Pipeline: pipelineId.String()}); err != nil {
		l.ErrorContext(r.Context(), "failed to write response", "err", err)
	}
}

func manualPairsToPipelinePairs(inputs []*org_tangled.CiTriggerManual_Pair) []*workflow.TriggerPair {
	if len(inputs) == 0 {
		return nil
	}
	pairs := make([]*workflow.TriggerPair, 0, len(inputs))
	for _, input := range inputs {
		if input == nil {
			continue
		}
		pairs = append(pairs, &workflow.TriggerPair{Key: input.Key, Value: input.Value})
	}
	return pairs
}

func deref(s *string) string {
	if s == nil {
		return ""
	}
	return *s
}
