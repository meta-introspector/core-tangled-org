package mill

import (
	"errors"
	"fmt"

	millproto "tangled.org/core/spindle/mill/proto"
	millv1 "tangled.org/core/spindle/mill/proto/gen"
)

func (m *Mill) handleGitTokenRequest(s *millSession, req *millv1.GitTokenRequest) {
	resp := &millv1.GitTokenResponse{RequestId: req.GetRequestId()}
	token, err := m.gitToken(s, req.GetLeaseId())
	if err != nil {
		resp.Error = err.Error()
	} else {
		resp.Token = token
	}
	_ = s.send(&millproto.Message{GitTokenResp: resp})
}

// fork runs clone the fork and get no token
func (m *Mill) gitToken(s *millSession, leaseID string) (string, error) {
	lease, err := m.sessionLease(s, leaseID)
	if err != nil {
		return "", err
	}
	lease.mu.Lock()
	mint, own := lease.mintCloneToken, lease.clonesOwnRepo
	lease.mu.Unlock()
	if !own || mint == nil || lease.getState() == leaseDone {
		return "", fmt.Errorf("lease %q has no clone grant", leaseID)
	}
	if cancelled, _ := lease.cancelRequested(); cancelled {
		return "", errors.New("lease was cancelled")
	}
	return mint(s.ctx)
}
