package executor

import (
	"context"
	"errors"
	"time"

	"tangled.org/core/spindle/internal/authoritylease"

	millproto "tangled.org/core/spindle/mill/proto"
	millv1 "tangled.org/core/spindle/mill/proto/gen"
)

// shorter than the debug listener's own auth timeout, so a slow mill refuses instead of stalling the login
const debugKeyAskTimeout = 4 * time.Second

// asks the mill whether a key may open a debug shell. the mill resolves the repo from the lease, so
// the executor can't ask about a repo it wasn't given
type DebugKeyClient struct {
	*millAsker[*millv1.DebugKeyResponse]
}

func NewDebugKeyClient() *DebugKeyClient {
	return &DebugKeyClient{newMillAsker[*millv1.DebugKeyResponse]()}
}

// fails closed, any error or silence from the mill refuses the key
func (c *DebugKeyClient) ForLease(leaseID string) func(ctx context.Context, key []byte) bool {
	check := c.LeaseCheck(leaseID)
	return func(ctx context.Context, key []byte) bool { return check(ctx, key) == nil }
}

func (c *DebugKeyClient) LeaseCheck(leaseID string) func(ctx context.Context, key []byte) error {
	return func(ctx context.Context, key []byte) error {
		ctx, cancel := context.WithTimeout(ctx, debugKeyAskTimeout)
		defer cancel()
		resp, err := c.ask(ctx, func(requestID string) *millproto.Message {
			return &millproto.Message{DebugKeyReq: &millv1.DebugKeyRequest{RequestId: requestID, LeaseId: leaseID, PublicKey: key}}
		})
		if err != nil && (err.Error() == authoritylease.ErrUnavailable.Error() || errors.Is(err, context.DeadlineExceeded)) {
			return authoritylease.ErrUnavailable
		}
		if err != nil || !resp.GetAllowed() {
			return errors.New("debug key refused")
		}
		return nil
	}
}
