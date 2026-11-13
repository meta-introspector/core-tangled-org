package executor

import (
	"context"
	"testing"

	millproto "tangled.org/core/spindle/mill/proto"
	millv1 "tangled.org/core/spindle/mill/proto/gen"
)

func askForToken(t *testing.T, answer func(*GitTokenClient, *millv1.GitTokenRequest)) (string, error, *millv1.GitTokenRequest) {
	t.Helper()
	client := NewGitTokenClient()
	var asked *millv1.GitTokenRequest
	client.SetSendFn(func(msg *millproto.Message) error {
		asked = msg.GetGitTokenReq()
		go answer(client, asked)
		return nil
	})
	token, err := client.ForLease("lease-1")(context.Background())
	return token, err, asked
}

func TestGitTokenClientReturnsTheMillsToken(t *testing.T) {
	token, err, asked := askForToken(t, func(c *GitTokenClient, req *millv1.GitTokenRequest) {
		c.HandleResponse(&millv1.GitTokenResponse{RequestId: req.GetRequestId(), Token: "signed"})
	})
	if err != nil || token != "signed" {
		t.Fatalf("got %q, %v, want the mill's token", token, err)
	}
	if asked.GetLeaseId() != "lease-1" {
		t.Fatalf("asked %+v, want the lease it was given", asked)
	}
}

func TestGitTokenClientFailsWhenTheMillRefuses(t *testing.T) {
	token, err, _ := askForToken(t, func(c *GitTokenClient, req *millv1.GitTokenRequest) {
		c.HandleResponse(&millv1.GitTokenResponse{RequestId: req.GetRequestId(), Token: "signed", Error: "not its own repo"})
	})
	if err == nil || token != "" {
		t.Fatalf("got %q, %v, want the refusal", token, err)
	}
}

func TestGitTokenClientFailsOnDisconnect(t *testing.T) {
	token, err, _ := askForToken(t, func(c *GitTokenClient, _ *millv1.GitTokenRequest) {
		c.OnDisconnect()
	})
	if err == nil || token != "" {
		t.Fatalf("got %q, %v, want a disconnect error", token, err)
	}
}
