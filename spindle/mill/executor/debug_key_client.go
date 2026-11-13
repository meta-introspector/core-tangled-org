package executor

import (
	"context"
	"time"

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
	return func(ctx context.Context, key []byte) bool {
		ctx, cancel := context.WithTimeout(ctx, debugKeyAskTimeout)
		defer cancel()
		resp, err := c.ask(ctx, func(requestID string) *millproto.Message {
			return &millproto.Message{DebugKeyReq: &millv1.DebugKeyRequest{RequestId: requestID, LeaseId: leaseID, PublicKey: key}}
		})
		return err == nil && resp.GetAllowed()
	}
}
