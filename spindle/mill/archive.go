package mill

import (
	"context"
	"errors"
	"time"

	"github.com/bluesky-social/indigo/atproto/syntax"
	"tangled.org/core/spindle/observability"

	millproto "tangled.org/core/spindle/mill/proto"
	millv1 "tangled.org/core/spindle/mill/proto/gen"
)

func (m *Mill) handleAuthorizeArchive(s *millSession, req *millv1.AuthorizeArchiveRequest) {
	resp := &millv1.AuthorizeArchiveResponse{RequestId: req.GetRequestId()}
	if err := m.authorizeArchive(s, req.GetLeaseId(), req.GetRecovery()); err != nil {
		resp.Error = "archive authorization unavailable"
	}
	_ = s.send(&millproto.Message{AuthorizeArchiveResp: resp})
}

func (m *Mill) authorizeArchive(s *millSession, id string, recovery bool) error {
	lease, err := m.sessionLease(s, id)
	if err != nil {
		return err
	}
	lease.mu.Lock()
	check, state, cancelled := lease.checkAuthority, lease.state, lease.cancel
	visibility := lease.visibility
	lease.mu.Unlock()
	if cancelled || (state != leaseCommitting && state != leaseRunning) {
		return errors.New("lease has no archive grant")
	}
	ctx, cancel := context.WithTimeout(s.ctx, 5*time.Second)
	defer cancel()
	if recovery && (visibility == observability.VisibilityPrivate || m.mayResumeRun == nil ||
		!m.mayResumeRun(ctx, syntax.DID(lease.repoDID), lease.wid.PipelineId)) {
		return errors.New("legacy archive is not a proven public run")
	}
	if check != nil {
		return check(ctx)
	}
	if recovery {
		return nil
	}
	return errors.New("lease has no archive grant")
}
