package spindle

import (
	"context"
	"encoding/json"
	"errors"
	"io"
	"log/slog"
	"slices"
	"testing"

	"github.com/bluesky-social/indigo/atproto/syntax"
	"github.com/samber/lo"
	"tangled.org/core/eventconsumer"
	"tangled.org/core/eventstream"
	knotdb "tangled.org/core/knotserver/db"
	"tangled.org/core/log"
	"tangled.org/core/rbac"
	"tangled.org/core/spindle/db"
)

func TestKnotStreamTracksCollaboratorsOnlyFromTheKnotHostingTheRepo(t *testing.T) {
	const knot, foreignKnot = "knot.nel.pet", "barnacle.nel.pet"
	const repoDid, subject = syntax.DID("did:plc:limpet"), syntax.DID("did:plc:boltless")
	type step struct {
		host   string
		op     knotdb.AclOp
		member bool
	}
	event := func(st step) eventstream.Event {
		record := lo.Ternary[any](st.member, knotdb.KnotMemberUpdate{Op: st.op, Subject: subject.String()}, knotdb.RepoCollaboratorUpdate{Op: st.op, Subject: subject.String(), Repo: repoDid.String()})
		return eventstream.Event{Rkey: "evt", Nsid: lo.Ternary(st.member, knotdb.KnotMemberUpdateNSID, knotdb.RepoCollaboratorUpdateNSID), EventJson: lo.Must(json.Marshal(record))}
	}

	for _, tc := range []struct {
		name             string
		steps            []step
		wantErr, granted bool
	}{
		{"an add grants the policy and writes the row", []step{{knot, knotdb.AclOpAdd, false}}, false, true},
		{"a remove revokes the policy and drops the row", []step{{knot, knotdb.AclOpAdd, false}, {knot, knotdb.AclOpRemove, false}}, false, false},
		{"an add from a knot that doesn't host the repo is dropped quietly", []step{{foreignKnot, knotdb.AclOpAdd, false}}, false, false},
		{"a remove from a knot that doesn't host the repo can't revoke the grant", []step{{knot, knotdb.AclOpAdd, false}, {foreignKnot, knotdb.AclOpRemove, false}}, false, true},
		{"an unrecognized op is an error rather than a silent drop", []step{{knot, knotdb.AclOp("bogus"), false}}, true, false},
		{"a knot memberUpdate is ignored because knot membership is not repo access", []step{{knot, knotdb.AclOpAdd, true}}, false, false},
	} {
		t.Run(tc.name, func(t *testing.T) {
			d, e := newTestSpindleDB(t)
			quiet := slog.New(slog.NewTextHandler(io.Discard, nil))
			ctx, s := log.IntoContext(context.Background(), quiet), &Spindle{db: d, e: e, l: quiet}
			lo.Must0(d.AddRepo(db.Repo{Knot: knot, Owner: "did:plc:akshay", Rkey: "3kqrstuvwxyz", RepoDid: repoDid}))

			err := lo.Reduce(tc.steps, func(acc error, st step, _ int) error {
				return errors.Join(acc, s.processKnotStream(ctx, eventconsumer.Source{Kind: eventconsumer.KindKnot, Host: st.host}, event(st)))
			}, nil)
			if (err != nil) != tc.wantErr {
				t.Fatalf("processKnotStream err = %v, want an error: %v", err, tc.wantErr)
			}

			wantPerms := lo.Ternary(tc.granted, []string{"repo:collaborator", "repo:push", "repo:settings"}, nil)
			perms := slices.Sorted(slices.Values(s.e.GetPermissionsInRepo(subject.String(), rbac.ThisServer, repoDid.String())))
			if !slices.Equal(perms, wantPerms) {
				t.Errorf("permissions = %v, want %v", perms, wantPerms)
			}
			if held := slices.ContainsFunc(lo.Must(s.db.ListCollaboratorsByRepoDid(repoDid)), func(c db.RepoCollaborator) bool { return c.Subject == subject }); held != tc.granted {
				t.Errorf("repo_collaborators row present = %v, want %v", held, tc.granted)
			}
		})
	}
}
