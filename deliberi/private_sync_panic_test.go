package deliberi

import (
	"context"
	"encoding/json"
	"testing"

	"github.com/bluesky-social/indigo/atproto/syntax"
	"tangled.org/core/api/org_tangled"
)

const nullOpsPage = `{"ops":[null]}`

type nullOpsMirror struct {
	*fakeSpaceMirror
}

func (m nullOpsMirror) Ops(context.Context, syntax.DID, syntax.DID, string, string) (*org_tangled.SpaceListRepoOps_Output, error) {
	var out org_tangled.SpaceListRepoOps_Output
	if err := json.Unmarshal([]byte(nullOpsPage), &out); err != nil {
		return nil, err
	}
	return &out, nil
}

type panickingMirror struct {
	*fakeSpaceMirror
}

func (m panickingMirror) Ops(context.Context, syntax.DID, syntax.DID, string, string) (*org_tangled.SpaceListRepoOps_Output, error) {
	panic("a decoder bug we haven't found yet")
}

func withoutPanic(t *testing.T, what string, fn func() error) error {
	t.Helper()
	defer func() {
		if p := recover(); p != nil {
			t.Errorf("%s panicked, which would kill deliberi: %v", what, p)
		}
	}()
	return fn()
}

func TestANullOpInAPullIsAnError(t *testing.T) {
	w := newSpaceWorld(t)
	w.synced(t)
	w.privateSync.mirror = nullOpsMirror{w.mirror}

	if err := withoutPanic(t, "a pull of "+nullOpsPage, func() error { return w.fill(context.Background(), repoDid) }); err == nil {
		t.Errorf("a pull took a page of %s without an error", nullOpsPage)
	}
}

func TestANullOpInABootstrapIsAnError(t *testing.T) {
	w := newSpaceWorld(t)
	w.seed()
	w.privateSync.mirror = nullOpsMirror{w.mirror}

	if err := withoutPanic(t, "a bootstrap of "+nullOpsPage, func() error {
		_, err := w.bootstrap(context.Background(), repoDid)
		return err
	}); err == nil {
		t.Errorf("a bootstrap took a page of %s without an error", nullOpsPage)
	}
}

func TestAPanicFillingASpaceMarksItFailedAndKeepsSyncing(t *testing.T) {
	w := newSpaceWorld(t)
	w.synced(t)
	w.privateSync.mirror = panickingMirror{w.mirror}
	w.dirty.Insert(repoDid)

	withoutPanic(t, "work on a panicking fill", func() error { w.work(context.Background()); return nil })

	if !w.failed.Contains(repoDid) || w.failures[repoDid].count != 1 {
		t.Errorf("the space whose fill panicked isn't marked failed: failed %v, failures %v", w.failed.Contains(repoDid), w.failures[repoDid])
	}
}
