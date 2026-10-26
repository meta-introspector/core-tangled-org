package xrpc

import (
	"errors"
	"fmt"
	"net/http"

	"tangled.org/core/api/org_tangled"
	"tangled.org/core/spindle/knotclient"
	xrpcerr "tangled.org/core/xrpc/errors"
)

func (x *Xrpc) handleOrgTangledCiGetWorkflowDefinition(w http.ResponseWriter, r *http.Request) {
	q := r.URL.Query()
	repo, xerr, ok := x.resolveKnownRepoDid(q.Get("repo"))
	if !ok {
		writeKnownRepoError(w, xerr)
		return
	}
	workflowID := q.Get("workflow")
	if len(workflowID) < 1 || len(workflowID) > 128 {
		writeError(w, invalidRequest(fmt.Errorf("workflow length must be between 1 and 128")), http.StatusBadRequest)
		return
	}
	workflows, err := x.Trigger.ListWorkflowDefinitions(r.Context(), repo, "HEAD")
	if errors.Is(err, ErrDefinitionsBusy) {
		writeError(w, xrpcerr.GenericError(err), http.StatusTooManyRequests)
		return
	}
	if err != nil {
		writeError(w, xrpcerr.GenericError(err), http.StatusInternalServerError)
		return
	}
	for _, workflow := range workflows {
		if workflow != nil && workflow.ID == workflowID {
			mapped, err := toOrgWorkflowDefinition(workflow)
			if err != nil {
				writeError(w, xrpcerr.GenericError(err), http.StatusInternalServerError)
				return
			}
			x.writeResponse(w, r, http.StatusOK, org_tangled.CiGetWorkflowDefinition_Output{Workflow: mapped})
			return
		}
	}
	writeError(w, xrpcerr.NewXrpcError(xrpcerr.WithTag("WorkflowNotFound"), xrpcerr.WithError(fmt.Errorf("workflow %q not found", workflowID))), http.StatusNotFound)
}

func (x *Xrpc) handleOrgTangledCiListWorkflowDefinitions(w http.ResponseWriter, r *http.Request) {
	q := r.URL.Query()
	repo, xerr, ok := x.resolveKnownRepoDid(q.Get("repo"))
	if !ok {
		writeKnownRepoError(w, xerr)
		return
	}
	ref := q.Get("ref")
	if len(ref) > 256 {
		writeError(w, invalidRequest(fmt.Errorf("ref is too long")), http.StatusBadRequest)
		return
	}
	workflows, err := x.Trigger.ListWorkflowDefinitions(r.Context(), repo, ref)
	if errors.Is(err, ErrDefinitionsBusy) {
		writeError(w, xrpcerr.GenericError(err), http.StatusTooManyRequests)
		return
	}
	if errors.Is(err, knotclient.ErrRefNotFound) {
		writeError(w, xrpcerr.NewXrpcError(xrpcerr.WithTag("RefNotFound"), xrpcerr.WithError(err)), http.StatusNotFound)
		return
	}
	if err != nil {
		writeError(w, xrpcerr.GenericError(err), http.StatusInternalServerError)
		return
	}
	mapped := make([]*org_tangled.CiWorkflow, 0, len(workflows))
	for _, workflow := range workflows {
		definition, err := toOrgWorkflowDefinition(workflow)
		if err != nil {
			writeError(w, xrpcerr.GenericError(err), http.StatusInternalServerError)
			return
		}
		mapped = append(mapped, definition)
	}
	x.writeResponse(w, r, http.StatusOK, org_tangled.CiListWorkflowDefinitions_Output{Workflows: mapped})
}
