package nsapi

import (
	"context"
	"errors"
	"time"

	iamgrpc "buf.build/gen/go/namespace/cloud/grpc/go/proto/namespace/cloud/iam/v1beta/iamv1betagrpc"
	iampb "buf.build/gen/go/namespace/cloud/protocolbuffers/go/proto/namespace/cloud/iam/v1beta"
	"google.golang.org/protobuf/types/known/durationpb"
)

// ExchangeOIDC trades an oidc id token for a workspace token
//
// namespace checks the token against the trust relationships of the workspace
func (c *Client) ExchangeOIDC(ctx context.Context, workspace WorkspaceID, idToken string, lifetime time.Duration) (Token, error) {
	conn, err := c.conns.get(c.iam)
	if err != nil {
		return Token{}, err
	}
	var resp *iampb.IssueTenantTokenResponse
	err = c.call(ctx, exchangeRetry, func(ctx context.Context) (err error) {
		resp, err = iamgrpc.NewTokenServiceClient(conn).IssueTenantTokenWithOIDC(ctx, &iampb.IssueTenantTokenWithOIDCRequest{
			TenantId:  string(workspace),
			OidcToken: idToken,
			Duration:  durationpb.New(lifetime),
		})
		return err
	})
	if err != nil {
		return Token{}, exchangeError(err)
	}
	if resp.GetBearerToken() == "" {
		return Token{}, errors.New("Namespace answered without a workspace token.")
	}
	return NewToken(resp.GetBearerToken()), nil
}
