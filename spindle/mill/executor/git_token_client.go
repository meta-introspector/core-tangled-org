package executor

import (
	"context"
	"time"

	millproto "tangled.org/core/spindle/mill/proto"
	millv1 "tangled.org/core/spindle/mill/proto/gen"
)

// a slow mill means an anonymous clone, not a failed run
const gitTokenAskTimeout = 10 * time.Second

type GitTokenClient struct {
	*millAsker[*millv1.GitTokenResponse]
}

func NewGitTokenClient() *GitTokenClient {
	return &GitTokenClient{newMillAsker[*millv1.GitTokenResponse]()}
}

func (c *GitTokenClient) ForLease(leaseID string) func(context.Context) (string, error) {
	return func(ctx context.Context) (string, error) {
		ctx, cancel := context.WithTimeout(ctx, gitTokenAskTimeout)
		defer cancel()
		resp, err := c.ask(ctx, func(requestID string) *millproto.Message {
			return &millproto.Message{GitTokenReq: &millv1.GitTokenRequest{RequestId: requestID, LeaseId: leaseID}}
		})
		if err != nil {
			return "", err
		}
		return resp.GetToken(), nil
	}
}
