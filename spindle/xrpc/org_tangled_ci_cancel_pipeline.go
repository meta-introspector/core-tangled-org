package xrpc

import (
	"database/sql"
	"encoding/json"
	"errors"
	"fmt"
	"net/http"

	"github.com/bluesky-social/indigo/atproto/syntax"
	"tangled.org/core/api/org_tangled"
	"tangled.org/core/spindle/engine"
	"tangled.org/core/spindle/models"
	xrpcerr "tangled.org/core/xrpc/errors"
)

func (x *Xrpc) handleOrgTangledCiCancelPipeline(w http.ResponseWriter, r *http.Request) {
	l := x.Logger
	fail := func(e xrpcerr.XrpcError) {
		l.ErrorContext(r.Context(), "failed", "kind", e.Tag, "error", e.Message)
		writeRepoRequestError(w, e)
	}
	l.DebugContext(r.Context(), "cancel pipeline")

	actorDid, ok := r.Context().Value(ActorDid).(syntax.DID)
	if !ok {
		fail(xrpcerr.MissingActorDidError)
		return
	}

	var input org_tangled.CiCancelPipeline_Input
	if err := json.NewDecoder(r.Body).Decode(&input); err != nil {
		fail(invalidRequest(err))
		return
	}

	// pipeline ids are opaque, any format. the GetPipeline + repo-ownership check
	// below is the real gate; it also covers existence.
	if input.Pipeline == "" {
		fail(invalidRequest(fmt.Errorf("pipeline is required")))
		return
	}

	repoDid, xerr, ok := x.resolveOwnedRepo(r, input.Repo)
	if !ok {
		fail(xerr)
		return
	}
	// the actor is only authorized against input.Repo, so make sure the
	// pipeline actually belongs to it before cancelling anything
	p, err := x.Db.GetPipeline(r.Context(), models.PipelineId(input.Pipeline))
	if errors.Is(err, sql.ErrNoRows) {
		fail(pipelineNotFound(fmt.Errorf("pipeline %s not found", input.Pipeline)))
		return
	}
	if err != nil {
		fail(xrpcerr.GenericError(fmt.Errorf("failed to get pipeline: %w", err)))
		return
	}
	if p.RepoDID != repoDid.String() {
		fail(xrpcerr.AccessControlError(actorDid.String()))
		return
	}

	pipelineId := models.PipelineId(input.Pipeline)
	l = l.With("input.pipeline", input.Pipeline, "input.workflows", input.Workflows)

	workflows := input.Workflows
	if len(workflows) == 0 {
		// cancel every workflow when none are specified
		for _, w := range p.Workflows {
			workflows = append(workflows, w.Name)
		}
	}

	canceled := false
	defer func() {
		l.DebugContext(r.Context(), "canceled pipeline", "canceled", canceled)
	}()

	for _, wName := range workflows {
		wid := models.WorkflowId{
			PipelineId: pipelineId,
			Name:       wName,
		}
		l.DebugContext(r.Context(), "cancel pipeline", "wid", wid)

		// dont cancel a workflow that already finished
		st, err := x.Db.GetStatus(wid)
		if err == nil && st.IsFinish() {
			continue
		}

		if err := x.Db.StatusCancelled(wid, "User canceled the workflow", -1, x.Notifier); err != nil {
			fail(xrpcerr.GenericError(fmt.Errorf("failed to emit status cancelled: %w", err)))
			return
		}

		engine.CancelWorkflow(wid)

		for _, eng := range x.Engines {
			l.DebugContext(r.Context(), "destroying workflow", "wid", wid)
			if err := eng.DestroyWorkflow(r.Context(), wid); err != nil {
				fail(xrpcerr.GenericError(fmt.Errorf("failed to destroy workflow: %w", err)))
				return
			}
		}
	}

	canceled = true

	w.WriteHeader(http.StatusOK)
}
