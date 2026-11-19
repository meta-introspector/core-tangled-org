package deliberi

import (
	"context"
	"errors"
	"slices"
	"strconv"
	"testing"
	"time"

	"github.com/bluesky-social/indigo/atproto/syntax"
	"tangled.org/core/api/org_tangled"
	deldb "tangled.org/core/deliberi/db"
	"tangled.org/core/jetstream"
)

const spaceKnot = syntax.DID("did:web:knot.example")

var revClock = time.Now().Add(time.Hour).UnixMicro()

// a rev that sorts after every earlier one and counts as live
func nextRev() string {
	revClock++
	return syntax.NewTID(revClock, 0).String()
}

// what the mirror says about one space, for the sync to read
type fakeSpaceMirror struct {
	tip      string
	pageSize int
	records  map[string][]mirrorRecord
	ops      []*org_tangled.SpaceListRepoOps_OpEntry
	listed   []*org_tangled.SpaceListSpaces_SpaceView

	knotErr, opsErr error
	// a page of records that fails, counted over all collections
	failRecordsPage int
	recordPages     int
	asked           []string
}

func (m *fakeSpaceMirror) put(collection, rkey, value string) mirrorRecord {
	rec := mirrorRecord{Uri: "at://" + repoDid + "/" + collection + "/" + rkey, Cid: "cid-" + rkey + "-" + strconv.Itoa(len(m.records[collection])), Value: []byte(value)}
	if m.records == nil {
		m.records = map[string][]mirrorRecord{}
	}
	i := slices.IndexFunc(m.records[collection], func(r mirrorRecord) bool { return r.Uri == rec.Uri })
	if i >= 0 {
		m.records[collection][i] = rec
	} else {
		m.records[collection] = append(m.records[collection], rec)
	}
	return rec
}

func (m *fakeSpaceMirror) KnotOf(context.Context, syntax.DID) (syntax.DID, error) {
	return spaceKnot, m.knotErr
}

func (m *fakeSpaceMirror) Tip(context.Context, syntax.DID, syntax.DID) (string, error) {
	return m.tip, nil
}

func (m *fakeSpaceMirror) Collections(context.Context, syntax.DID, syntax.DID) ([]string, error) {
	// not everything in a space is ours to read
	names := []string{"org.tangled.repo.refs"}
	for collection := range m.records {
		names = append(names, collection)
	}
	slices.Sort(names)
	return names, nil
}

func (m *fakeSpaceMirror) Records(_ context.Context, _, _ syntax.DID, collection, cursor string) (recordsPage, error) {
	m.asked = append(m.asked, collection)
	m.recordPages++
	if m.failRecordsPage == m.recordPages {
		return recordsPage{}, errors.New("the mirror hiccuped")
	}
	from, _ := strconv.Atoi(cursor)
	all := m.records[collection]
	size := m.pageSize
	if size == 0 {
		size = 100
	}
	page := recordsPage{Records: all[min(from, len(all)):min(from+size, len(all))]}
	if from+size < len(all) {
		page.Cursor = strconv.Itoa(from + size)
	}
	return page, nil
}

func (m *fakeSpaceMirror) Record(_ context.Context, _, _ syntax.DID, collection, rkey string) (mirrorRecord, error) {
	for _, rec := range m.records[collection] {
		if rec.Uri == "at://"+repoDid+"/"+collection+"/"+rkey {
			return rec, nil
		}
	}
	return mirrorRecord{}, errRecordNotFound
}

func (m *fakeSpaceMirror) Ops(_ context.Context, _, _ syntax.DID, since, _ string) (*org_tangled.SpaceListRepoOps_Output, error) {
	if m.opsErr != nil {
		return nil, m.opsErr
	}
	var out org_tangled.SpaceListRepoOps_Output
	for _, op := range m.ops {
		if op.Rev > since {
			out.Ops = append(out.Ops, op)
		}
	}
	return &out, nil
}

func (m *fakeSpaceMirror) PrivateRepos(context.Context, string) (*org_tangled.TempRepoListPrivateRepos_Output, error) {
	return &org_tangled.TempRepoListPrivateRepos_Output{Spaces: m.listed}, nil
}

type spaceWorld struct {
	*privateSync
	mirror *fakeSpaceMirror
}

func newSpaceWorld(t *testing.T) *spaceWorld {
	t.Helper()
	i := newTestIngester(t, fakeBobbin{})
	// the sync builds this from the mirror
	if _, err := i.db.Exec(`delete from repo_names`); err != nil {
		t.Fatal(err)
	}
	m := &fakeSpaceMirror{tip: nextRev()}
	return &spaceWorld{privateSync: &privateSync{ing: i, mirror: m, logger: i.logger}, mirror: m}
}

// a ticket, a comment on it, a patch, and a collaborator, in a repo of ownerDid
func (w *spaceWorld) fill() {
	w.mirror.put(repoManifestNSID, "self", manifestJSON(ownerDid))
	w.mirror.put(collaboratorNSID, collabDid, `{"$type":"org.tangled.graph.collaborator","createdAt":"2026-01-01T00:00:00Z"}`)
	w.mirror.put(ticketNSID, "1", ticketJSON("open", editorDid, `"body":{"$type":"org.tangled.markup.markdown","text":"steps"},`))
	w.mirror.put(commentNSID, "c1", commentJSON(ticketUri, "", otherDid))
	w.mirror.put(patchNSID, "p1", `{"ticket":"1"}`)
}

func saveWatermark(rev string) writer {
	return func(x deldb.Execer) error { return deldb.SaveWatermark(x, repoDid, rev) }
}

func TestPrivateOpsSaveTheirOwnPositionNotTheCursor(t *testing.T) {
	i := newTestIngester(t, fakeBobbin{})
	markPrivate(t, i)

	err := i.applyPrivate(context.Background(), ticketFrame(jetstream.CommitOperationCreate, "r2", "open", editorDid, ""), saveWatermark("r2"))
	if err != nil {
		t.Fatal(err)
	}

	if _, ok, _ := deldb.GetCursor(i.db); ok {
		t.Error("a private event moved the jetstream cursor")
	}
	if got, _ := deldb.GetWatermark(i.db, repoDid); got != "r2" {
		t.Errorf("watermark = %q, want r2", got)
	}
	if got := countFor(t, i, ownerDid); got != 1 {
		t.Errorf("owner rows = %d, want 1", got)
	}
}

func TestPrivateOpAndItsPositionCommitTogether(t *testing.T) {
	i := newTestIngester(t, fakeBobbin{})
	markPrivate(t, i)
	broken := errors.New("disk full")

	err := i.applyPrivate(context.Background(), ticketFrame(jetstream.CommitOperationCreate, "r2", "open", editorDid, ""),
		func(deldb.Execer) error { return broken })

	if !errors.Is(err, broken) {
		t.Fatalf("err = %v, want the position's", err)
	}
	if got := countFor(t, i, ownerDid); got != 0 {
		t.Errorf("owner rows = %d, want the event rolled back", got)
	}
	if _, _, err := deldb.GetIngested(i.db, ticketUri); err == nil {
		t.Error("the rev was kept without its position")
	}
}

func TestBootstrapBuildsTheRepoQuietly(t *testing.T) {
	w := newSpaceWorld(t)
	w.fill()
	w.mirror.pageSize = 1

	if err := w.bootstrap(context.Background(), repoDid); err != nil {
		t.Fatal(err)
	}

	i := w.ing
	if private, _ := deldb.IsPrivate(i.db, repoDid); !private {
		t.Error("the repo isn't marked private")
	}
	if got, _ := deldb.GetWatermark(i.db, repoDid); got != w.mirror.tip {
		t.Errorf("watermark = %q, want the tip %q", got, w.mirror.tip)
	}
	if owner, name := deldb.GetRepoOwner(i.db, repoDid), deldb.GetRepoName(i.db, repoDid); owner != ownerDid || name != "my-repo" {
		t.Errorf("owner/name = %q/%q", owner, name)
	}
	if got, _ := deldb.ListCollaborators(i.db, repoDid); !slices.Equal(got, []string{collabDid}) {
		t.Errorf("collaborators = %v", got)
	}
	if got := deldb.GetEntity(i.db, ticketUri); got.Title != "the ticket" || got.State != "open" {
		t.Errorf("ticket = %+v", got)
	}
	if rev, _, err := deldb.GetIngested(i.db, ticketUri); err != nil || rev != w.mirror.tip {
		t.Errorf("ticket rev = %q, %v, want the tip", rev, err)
	}
	if got := deldb.GetPatchTicket(i.db, "at://"+repoDid+"/"+patchNSID+"/p1"); got != ticketUri {
		t.Errorf("patch ticket = %q", got)
	}
	wantRecipients(t, i)
	if _, ok, _ := deldb.GetCursor(i.db); ok {
		t.Error("a bootstrap moved the jetstream cursor")
	}
	// membership first, and only what the ingester reads
	if want := []string{repoManifestNSID, collaboratorNSID, ticketNSID, patchNSID, commentNSID}; !slices.Equal(w.mirror.asked, want) {
		t.Errorf("listed %v, want %v", w.mirror.asked, want)
	}
}

func TestHalfListedBootstrapHoldsNothingAndRetries(t *testing.T) {
	w := newSpaceWorld(t)
	w.fill()
	w.mirror.failRecordsPage = 3

	if err := w.bootstrap(context.Background(), repoDid); err == nil {
		t.Fatal("a failed page went unnoticed")
	}
	if got, _ := deldb.GetWatermark(w.ing.db, repoDid); got != "" {
		t.Errorf("watermark = %q after a partial listing, want none", got)
	}

	if err := w.bootstrap(context.Background(), repoDid); err != nil {
		t.Fatal(err)
	}
	if got, _ := deldb.GetWatermark(w.ing.db, repoDid); got != w.mirror.tip {
		t.Errorf("watermark = %q, want the tip", got)
	}
	wantRecipients(t, w.ing)
}
