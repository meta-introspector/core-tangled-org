package mill

import (
	"context"
	"errors"
	"io"
	"log/slog"
	"testing"

	"github.com/bluesky-social/indigo/atproto/syntax"
	"pgregory.net/rapid"
	"tangled.org/core/pbt"

	millproto "tangled.org/core/spindle/mill/proto"
	millv1 "tangled.org/core/spindle/mill/proto/gen"
)

type fakeGitSigner struct {
	repos []syntax.DID
	err   error
}

func (f *fakeGitSigner) GitToken(repo syntax.DID) (string, error) {
	f.repos = append(f.repos, repo)
	return "token-for-" + repo.String(), f.err
}

type gitTokenEnv struct {
	m       *Mill
	sess    *millSession
	signer  *fakeGitSigner
	replies []*millv1.GitTokenResponse
}

func newGitTokenEnv(t *testing.T, clonesOwnRepo bool) *gitTokenEnv {
	t.Helper()
	e := &gitTokenEnv{signer: &fakeGitSigner{}}
	e.m = New(slog.New(slog.NewTextHandler(io.Discard, nil)), Config{})
	e.sess = newSession("node-a", "epoch-a", nil, scriptedEncoder(func(msg *millproto.Message) error {
		e.replies = append(e.replies, msg.GetGitTokenResp())
		return nil
	}), slog.New(slog.NewTextHandler(io.Discard, nil)))
	lease := newLease("lease-1", "node-a", "epoch-a", "microvm")
	lease.repoDID = "did:plc:leaserepo"
	lease.clonesOwnRepo = clonesOwnRepo
	lease.mintCloneToken = func(context.Context) (string, error) {
		return e.signer.GitToken(syntax.DID(lease.repoDID))
	}
	e.m.leases["lease-1"] = lease
	return e
}

func (e *gitTokenEnv) ask(t *testing.T, leaseID string) *millv1.GitTokenResponse {
	t.Helper()
	e.replies = nil
	e.m.handleGitTokenRequest(e.sess, &millv1.GitTokenRequest{RequestId: "r1", LeaseId: leaseID})
	if len(e.replies) != 1 || e.replies[0].GetRequestId() != "r1" {
		t.Fatalf("replies = %v, want exactly one for r1", e.replies)
	}
	return e.replies[0]
}

func TestMillSignsACloneTokenForTheLeasesRepo(t *testing.T) {
	e := newGitTokenEnv(t, true)
	resp := e.ask(t, "lease-1")
	if resp.GetToken() != "token-for-did:plc:leaserepo" || resp.GetError() != "" {
		t.Fatalf("mill answered %+v, want a token for the lease's repo", resp)
	}
}

func TestMillWontSignForAForkRun(t *testing.T) {
	e := newGitTokenEnv(t, false)
	if resp := e.ask(t, "lease-1"); resp.GetToken() != "" || resp.GetError() == "" {
		t.Fatalf("a run cloning a fork got %+v, want a refusal", resp)
	}
	if len(e.signer.repos) != 0 {
		t.Fatalf("signed for %v", e.signer.repos)
	}
}

func TestMillWontSignForAnotherNodesLease(t *testing.T) {
	e := newGitTokenEnv(t, true)
	other := newLease("lease-2", "node-b", "epoch-b", "microvm")
	other.repoDID = "did:plc:otherrepo"
	other.clonesOwnRepo = true
	e.m.leases["lease-2"] = other
	for _, lease := range []string{"lease-2", "no-such-lease"} {
		if resp := e.ask(t, lease); resp.GetToken() != "" || resp.GetError() == "" {
			t.Errorf("%s answered %+v, want a refusal", lease, resp)
		}
	}
	if len(e.signer.repos) != 0 {
		t.Fatalf("signed for %v", e.signer.repos)
	}
}

func TestCloneTokenFollowsTheLiveLease(test *testing.T) {
	pbt.Check(test, 100, func(t *rapid.T) {
		ownRepo := rapid.Bool().Draw(t, "clones its own repo")
		wrongNode := rapid.Bool().Draw(t, "other node")
		staleEpoch := rapid.Bool().Draw(t, "old session epoch")
		signerFails := rapid.Bool().Draw(t, "signing fails")
		repo := syntax.DID("did:plc:" + rapid.StringMatching(`[a-z]{8}`).Draw(t, "lease repo"))

		e := newGitTokenEnv(test, ownRepo)
		lease := e.m.leases["lease-1"]
		lease.repoDID = repo.String()
		if wrongNode {
			lease.nodeID = "node-b"
		}
		if staleEpoch {
			lease.epoch = "epoch-b"
		}
		if signerFails {
			e.signer.err = errors.New("test signer unavailable")
		}
		got := e.ask(test, "lease-1")
		canSign := ownRepo && !wrongNode && !staleEpoch
		if canSign {
			if len(e.signer.repos) != 1 || e.signer.repos[0] != repo {
				t.Fatalf("signer saw %v, want only the lease repo %s", e.signer.repos, repo)
			}
		} else if len(e.signer.repos) != 0 {
			t.Fatalf("ineligible lease reached the signer for %v", e.signer.repos)
		}
		if canSign && !signerFails {
			if got.GetToken() != "token-for-"+repo.String() || got.GetError() != "" {
				t.Fatalf("eligible lease got %v, want a token for %s", got, repo)
			}
		} else if got.GetToken() != "" || got.GetError() == "" {
			t.Fatalf("lease without a successful mint got %v, want only a refusal", got)
		}
	})
}
