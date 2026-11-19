package deliberi

import (
	"context"
	"errors"
	"fmt"
	"reflect"
	"slices"
	"strconv"
	"testing"
	"time"

	"github.com/bluesky-social/indigo/atproto/identity"
	"github.com/bluesky-social/indigo/atproto/syntax"
	"tangled.org/core/api/org_tangled"
	deldb "tangled.org/core/deliberi/db"
	models "tangled.org/core/deliberi/models"
	delxrpc "tangled.org/core/deliberi/xrpc"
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
	listErr  error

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

func (m *fakeSpaceMirror) drop(collection, rkey string) {
	uri := "at://" + repoDid + "/" + collection + "/" + rkey
	m.records[collection] = slices.DeleteFunc(m.records[collection], func(r mirrorRecord) bool { return r.Uri == uri })
}

// the knot takes a write: the record changes, the oplog grows and the tip moves
func (m *fakeSpaceMirror) write(action, collection, rkey, value string) string {
	rev := nextRev()
	if action == jetstream.CommitOperationDelete {
		m.drop(collection, rkey)
	} else {
		m.put(collection, rkey, value)
	}
	m.ops = append(m.ops, &org_tangled.SpaceListRepoOps_OpEntry{Action: action, Collection: collection, Rev: rev, Rkey: rkey})
	m.tip = rev
	return rev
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
	if err := m.opsErr; err != nil {
		m.opsErr = nil
		return nil, err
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
	if m.listErr != nil {
		return nil, m.listErr
	}
	return &org_tangled.TempRepoListPrivateRepos_Output{Spaces: m.listed}, nil
}

// pocket, with the declarations people have made
type fakeDeclarations struct {
	declared map[string]syntax.DID
	err      error
	asked    int
}

func (p *fakeDeclarations) Declaration(_ context.Context, owner syntax.DID, slug string) (syntax.DID, error) {
	p.asked++
	if p.err != nil {
		return "", p.err
	}
	repo, ok := p.declared[owner.String()+"/"+slug]
	if !ok {
		return "", errRecordNotFound
	}
	return repo, nil
}

type spaceWorld struct {
	*privateSync
	mirror *fakeSpaceMirror
	pocket *fakeDeclarations
	now    time.Time
}

func newSpaceWorld(t *testing.T) *spaceWorld {
	t.Helper()
	i := newTestIngester(t, fakeBobbin{})
	// the sync builds this from the mirror
	if _, err := i.db.Exec(`delete from repo_names`); err != nil {
		t.Fatal(err)
	}
	m := &fakeSpaceMirror{tip: nextRev()}
	p := &fakeDeclarations{declared: map[string]syntax.DID{ownerDid + "/my-repo": repoDid}}
	w := &spaceWorld{mirror: m, pocket: p, now: time.Now()}
	w.privateSync = newPrivateSync(i, m, p)
	w.privateSync.now = func() time.Time { return w.now }
	return w
}

// a ticket, a comment on it, a patch, and a collaborator, in a repo of ownerDid
func (w *spaceWorld) seed() {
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
	w.seed()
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
	w.seed()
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

func TestRetryAfterAFailedBootstrapForgetsWhoLeftAndWhatWasDeleted(t *testing.T) {
	w := newSpaceWorld(t)
	w.seed()
	// the manifest, the collaborators and then the tickets, which fail
	w.mirror.failRecordsPage = 3
	if err := w.bootstrap(context.Background(), repoDid); err == nil {
		t.Fatal("a failed page went unnoticed")
	}

	w.mirror.drop(collaboratorNSID, collabDid)
	w.mirror.drop(ticketNSID, "1")
	w.mirror.tip = nextRev()
	if err := w.bootstrap(context.Background(), repoDid); err != nil {
		t.Fatal(err)
	}

	if got, _ := deldb.ListCollaborators(w.ing.db, repoDid); len(got) != 0 {
		t.Errorf("collaborators = %v, want the one who left gone", got)
	}
	if got := deldb.GetEntity(w.ing.db, ticketUri); got.Kind != "" {
		t.Errorf("a ticket deleted since the failed attempt is still known: %+v", got)
	}
}

const secondTicketUri = "at://" + repoDid + "/" + ticketNSID + "/2"

// carol has a notice about the second ticket, and bob has that one and one about a comment on the first
func (w *spaceWorld) busy(t *testing.T) {
	t.Helper()
	ctx := context.Background()
	w.seed()
	if err := w.bootstrap(ctx, repoDid); err != nil {
		t.Fatal(err)
	}
	w.mirror.put(ticketNSID, "2", ticketJSON("open", editorDid, ""))
	w.mirror.put(commentNSID, "c2", commentJSON(ticketUri, "", otherDid))
	for _, e := range []*jetstream.Event{
		frame(repoDid, jetstream.CommitOperationCreate, ticketNSID, "2", nextRev(), ticketJSON("open", editorDid, "")),
		frame(repoDid, jetstream.CommitOperationCreate, commentNSID, "c2", nextRev(), commentJSON(ticketUri, "", otherDid)),
	} {
		if err := w.ing.applyPrivate(ctx, e, nil); err != nil {
			t.Fatal(err)
		}
	}
	if len(notifsFor(t, w.ing, ownerDid)) != 2 || len(notifsFor(t, w.ing, collabDid)) != 1 {
		t.Fatalf("setup: owner has %d notices and carol %d", len(notifsFor(t, w.ing, ownerDid)), len(notifsFor(t, w.ing, collabDid)))
	}
	if err := deldb.LapsePrivateRepo(w.ing.db, repoDid); err != nil {
		t.Fatal(err)
	}
	w.mirror.drop(collaboratorNSID, collabDid)
	w.mirror.drop(ticketNSID, "2")
	w.mirror.tip = nextRev()
}

func TestRebootstrapDropsNoticesOfWhoLeftAndOfWhatWasDeleted(t *testing.T) {
	w := newSpaceWorld(t)
	w.busy(t)

	if err := w.bootstrap(context.Background(), repoDid); err != nil {
		t.Fatal(err)
	}

	if got := notifsFor(t, w.ing, collabDid); len(got) != 0 {
		t.Errorf("carol still has %d notices", len(got))
	}
	got := notifsFor(t, w.ing, ownerDid)
	if len(got) != 1 || got[0].AtUri != "at://"+repoDid+"/"+commentNSID+"/c2" {
		t.Errorf("owner's notices = %+v, want only the one about the comment", got)
	}
	wantRecipients(t, w.ing, ownerDid)
}

func TestHalfListedRebootstrapDeletesNothing(t *testing.T) {
	w := newSpaceWorld(t)
	w.busy(t)
	// the manifest is page 1 and the collaborators page 2
	w.mirror.failRecordsPage = w.mirror.recordPages + 2

	if err := w.bootstrap(context.Background(), repoDid); err == nil {
		t.Fatal("a failed page went unnoticed")
	}

	if len(notifsFor(t, w.ing, collabDid)) != 1 || len(notifsFor(t, w.ing, ownerDid)) != 2 {
		t.Errorf("a half-listed repo cost notices: owner %d, carol %d", len(notifsFor(t, w.ing, ownerDid)), len(notifsFor(t, w.ing, collabDid)))
	}
}

func (w *spaceWorld) synced(t *testing.T) {
	t.Helper()
	w.seed()
	if err := w.bootstrap(context.Background(), repoDid); err != nil {
		t.Fatal(err)
	}
}

func (w *spaceWorld) fillSpace(t *testing.T) {
	t.Helper()
	if err := w.fill(context.Background(), repoDid); err != nil {
		t.Fatal(err)
	}
}

func TestPulledWriteNotifiesOnceAndReplaysAddNothing(t *testing.T) {
	w := newSpaceWorld(t)
	w.synced(t)
	was := w.mirror.tip

	rev := w.mirror.write(jetstream.CommitOperationCreate, ticketNSID, "2", ticketJSON("open", editorDid, ""))
	w.fillSpace(t)

	if got, _ := deldb.GetWatermark(w.ing.db, repoDid); got != rev {
		t.Errorf("watermark = %q, want %q", got, rev)
	}
	for _, did := range []string{ownerDid, collabDid} {
		if n := onlyFor(t, w.ing, did); n.EntityAt != secondTicketUri || n.Type != models.NotificationTypeIssueCreated {
			t.Errorf("%s got %+v", did, n)
		}
	}

	// the same ops again, as after a crash that kept the writes but not the position
	if err := deldb.SaveWatermark(w.ing.db, repoDid, was); err != nil {
		t.Fatal(err)
	}
	w.fillSpace(t)
	if len(notifsFor(t, w.ing, ownerDid)) != 1 || len(notifsFor(t, w.ing, collabDid)) != 1 {
		t.Error("a replayed op notified again")
	}
	if _, ok, _ := deldb.GetCursor(w.ing.db); ok {
		t.Error("a pull moved the jetstream cursor")
	}
}

func TestPulledStateChangesAndDeletes(t *testing.T) {
	w := newSpaceWorld(t)
	w.synced(t)

	w.mirror.write(jetstream.CommitOperationUpdate, ticketNSID, "1", ticketJSON("closed", collabDid, ""))
	w.fillSpace(t)
	if n := byType(t, w.ing, ownerDid, models.NotificationTypeIssueClosed); n.ActorDid != collabDid {
		t.Errorf("close notice = %+v", n)
	}

	w.mirror.write(jetstream.CommitOperationDelete, ticketNSID, "1", "")
	w.fillSpace(t)
	if _, _, err := deldb.GetIngested(w.ing.db, ticketUri); err != nil {
		t.Errorf("a deleted ticket keeps its tombstone: %v", err)
	}
	if got := deldb.GetEntity(w.ing.db, ticketUri); got.Kind != "" {
		t.Errorf("deleted ticket is still known: %+v", got)
	}
	wantRecipients(t, w.ing)
}

func TestPullMovesPastWhatItCannotUse(t *testing.T) {
	w := newSpaceWorld(t)
	w.synced(t)

	w.mirror.write(jetstream.CommitOperationUpdate, "org.tangled.repo.refs", "self", `{}`)
	gone := w.mirror.write(jetstream.CommitOperationCreate, commentNSID, "c9", commentJSON(ticketUri, "", otherDid))
	w.mirror.drop(commentNSID, "c9")
	w.fillSpace(t)

	if got, _ := deldb.GetWatermark(w.ing.db, repoDid); got != gone {
		t.Errorf("watermark = %q, want %q: an op it can't use still counts", got, gone)
	}
	wantRecipients(t, w.ing)
}

func TestSinceTooOldRebuildsTheRepoQuietly(t *testing.T) {
	w := newSpaceWorld(t)
	w.synced(t)
	w.mirror.write(jetstream.CommitOperationCreate, ticketNSID, "2", ticketJSON("open", editorDid, ""))
	w.fillSpace(t)
	if len(notifsFor(t, w.ing, collabDid)) != 1 {
		t.Fatal("setup: carol wasn't told about the second ticket")
	}

	// the knot changed things without a log that reaches back to them
	w.mirror.drop(collaboratorNSID, collabDid)
	w.mirror.drop(ticketNSID, "2")
	w.mirror.put(ticketNSID, "3", ticketJSON("open", editorDid, ""))
	w.mirror.tip = nextRev()
	w.mirror.opsErr = errSinceTooOld

	w.fillSpace(t)

	if got, _ := deldb.GetWatermark(w.ing.db, repoDid); got != w.mirror.tip {
		t.Errorf("watermark = %q, want the new tip", got)
	}
	if got := deldb.GetEntity(w.ing.db, secondTicketUri); got.Kind != "" {
		t.Errorf("a ticket deleted in the gap is still known: %+v", got)
	}
	if got := deldb.GetEntity(w.ing.db, "at://"+repoDid+"/"+ticketNSID+"/3"); got.Kind == "" {
		t.Error("a ticket made in the gap is unknown")
	}
	// carol left, so her notice goes. the ticket's own is gone with it, and there's no new one
	wantRecipients(t, w.ing)
}

func TestSpaceNotFoundLapsesAndTheNextFillBootstrapsAgain(t *testing.T) {
	w := newSpaceWorld(t)
	w.synced(t)
	w.mirror.write(jetstream.CommitOperationCreate, ticketNSID, "2", ticketJSON("open", editorDid, ""))
	w.fillSpace(t)
	rows := notifsFor(t, w.ing, ownerDid)

	w.mirror.opsErr = errSpaceNotFound
	w.fillSpace(t)

	if got, _ := deldb.GetWatermark(w.ing.db, repoDid); got != "" {
		t.Errorf("watermark = %q, want none: the space isn't held", got)
	}
	if got := deldb.GetEntity(w.ing.db, ticketUri); got.Kind != "" {
		t.Errorf("a lapsed space's ticket is still known: %+v", got)
	}
	if private, _ := deldb.IsPrivate(w.ing.db, repoDid); !private {
		t.Error("a lapsed space lost its mark")
	}
	if got := notifsFor(t, w.ing, ownerDid); !reflect.DeepEqual(got, rows) {
		t.Error("a lapse changed the owner's notices")
	}

	w.fillSpace(t)
	if got := notifsFor(t, w.ing, ownerDid); !reflect.DeepEqual(got, rows) {
		t.Error("coming back changed the owner's notices")
	}
	if got, _ := deldb.GetWatermark(w.ing.db, repoDid); got != w.mirror.tip {
		t.Errorf("watermark = %q after coming back, want the tip", got)
	}
}

func TestAnUnclaimedRepoNotifiesNobodyUntilItIsClaimed(t *testing.T) {
	w := newSpaceWorld(t)
	delete(w.pocket.declared, ownerDid+"/my-repo")
	w.synced(t)

	w.mirror.write(jetstream.CommitOperationCreate, ticketNSID, "2", ticketJSON("open", editorDid, ""))
	w.fillSpace(t)
	wantRecipients(t, w.ing)

	// the owner declares it, and the lookup comes round again
	w.pocket.declared[ownerDid+"/my-repo"] = repoDid
	w.now = w.now.Add(2 * time.Minute)
	w.checkClaims(context.Background())
	w.mirror.write(jetstream.CommitOperationCreate, ticketNSID, "3", ticketJSON("open", editorDid, ""))
	w.fillSpace(t)

	wantRecipients(t, w.ing, ownerDid, collabDid)
}

func manifestNamed(owner, name string) string {
	return `{"$type":"org.tangled.repo.manifest","createdAt":"2026-01-01T00:00:00Z","declaration":{"owner":"` + owner + `","name":"` + name + `"}}`
}

func TestARenameIsClaimedAgainBeforeItNotifies(t *testing.T) {
	w := newSpaceWorld(t)
	w.synced(t)
	w.mirror.write(jetstream.CommitOperationCreate, ticketNSID, "2", ticketJSON("open", editorDid, ""))
	w.fillSpace(t)
	wantRecipients(t, w.ing, ownerDid, collabDid)
	asked := w.pocket.asked

	// the new declaration is written before the old one goes, so it's there for the rename
	w.pocket.declared[ownerDid+"/renamed"] = repoDid
	w.mirror.write(jetstream.CommitOperationUpdate, repoManifestNSID, "self", manifestNamed(ownerDid, "Renamed"))
	w.mirror.write(jetstream.CommitOperationCreate, ticketNSID, "3", ticketJSON("open", editorDid, ""))
	w.fillSpace(t)

	if w.pocket.asked != asked+1 {
		t.Errorf("pocket was asked %d times for the rename, want 1", w.pocket.asked-asked)
	}
	if got := len(notifsFor(t, w.ing, collabDid)); got != 2 {
		t.Errorf("carol has %d notices, want 2: the rename lost the claim", got)
	}
}

func TestARenamePocketCannotConfirmBlocksNewNoticesButKeepsOldOnes(t *testing.T) {
	w := newSpaceWorld(t)
	w.synced(t)
	w.mirror.write(jetstream.CommitOperationCreate, ticketNSID, "2", ticketJSON("open", editorDid, ""))
	w.fillSpace(t)

	w.mirror.write(jetstream.CommitOperationUpdate, repoManifestNSID, "self", manifestNamed(ownerDid, "other-name"))
	w.mirror.write(jetstream.CommitOperationCreate, ticketNSID, "3", ticketJSON("open", editorDid, ""))
	w.fillSpace(t)

	if got := len(notifsFor(t, w.ing, ownerDid)); got != 1 {
		t.Errorf("owner has %d notices, want only the one from before the rename", got)
	}
}

func TestAClaimThatPocketAnswersWithAnErrorIsTriedAgainOnTheNextTick(t *testing.T) {
	w := newSpaceWorld(t)
	w.pocket.err = errors.New("pocket is down")
	w.synced(t)
	wantAsked := w.pocket.asked
	if wantAsked == 0 {
		t.Fatal("the bootstrap didn't look for a claim")
	}

	w.pocket.err = nil
	w.checkClaims(context.Background())

	if ok, _ := deldb.IsClaimed(w.ing.db, repoDid); !ok {
		t.Error("the repo wasn't claimed on the tick after pocket recovered")
	}
}

func TestAMissingDeclarationBacksOffFromOneMinuteToAnHour(t *testing.T) {
	w := newSpaceWorld(t)
	delete(w.pocket.declared, ownerDid+"/my-repo")
	w.synced(t)
	ctx := context.Background()

	asked := w.pocket.asked
	w.checkClaims(ctx)
	if w.pocket.asked != asked {
		t.Fatal("pocket was asked again at once")
	}
	for _, wait := range []time.Duration{time.Minute, 2 * time.Minute, 4 * time.Minute, 8 * time.Minute, 16 * time.Minute, 32 * time.Minute, time.Hour, time.Hour} {
		w.now = w.now.Add(wait - time.Second)
		w.checkClaims(ctx)
		if w.pocket.asked != asked {
			t.Fatalf("pocket was asked %v after the last miss, before the backoff of %v", wait-time.Second, wait)
		}
		w.now = w.now.Add(time.Second)
		w.checkClaims(ctx)
		asked++
		if w.pocket.asked != asked {
			t.Fatalf("pocket wasn't asked after %v", wait)
		}
	}
}

func (w *spaceWorld) lists(expiresAt string) {
	view := &org_tangled.SpaceListSpaces_SpaceView{Uri: repoDid}
	if expiresAt != "" {
		view.ExpiresAt = &expiresAt
	}
	w.mirror.listed = []*org_tangled.SpaceListSpaces_SpaceView{view}
}

func (w *spaceWorld) tickAndWork() {
	w.tick(context.Background())
	w.work(context.Background())
}

func (w *spaceWorld) held(t *testing.T) bool {
	t.Helper()
	mark, err := deldb.GetWatermark(w.ing.db, repoDid)
	if err != nil {
		t.Fatal(err)
	}
	return mark != ""
}

func TestARestartPullsWhatWasMissedAndNotifiesNothingTwice(t *testing.T) {
	w := newSpaceWorld(t)
	w.synced(t)
	w.mirror.write(jetstream.CommitOperationCreate, ticketNSID, "2", ticketJSON("open", editorDid, ""))
	w.fillSpace(t)
	listed := w.mirror.asked

	// down for a write, and then back up with only the db
	w.mirror.write(jetstream.CommitOperationCreate, ticketNSID, "3", ticketJSON("open", editorDid, ""))
	w.lists("")
	restarted := newPrivateSync(w.ing, w.mirror, w.pocket)
	restarted.recall(context.Background(), true)
	restarted.work(context.Background())

	if got := len(notifsFor(t, w.ing, ownerDid)); got != 2 {
		t.Errorf("owner has %d notices, want one per ticket", got)
	}
	if !slices.Equal(w.mirror.asked, listed) {
		t.Error("a restart listed the records again instead of pulling")
	}

	// and once more with nothing new
	again := newPrivateSync(w.ing, w.mirror, w.pocket)
	again.recall(context.Background(), true)
	again.work(context.Background())
	if got := len(notifsFor(t, w.ing, ownerDid)); got != 2 {
		t.Errorf("a second restart gave the owner %d notices", got)
	}
}

func TestTheTickLapsesWhatTheMirrorNoLongerHolds(t *testing.T) {
	for name, listing := range map[string]func(*spaceWorld){
		"unlisted": func(w *spaceWorld) { w.mirror.listed = nil },
		"expired":  func(w *spaceWorld) { w.lists(w.now.Add(-time.Second).UTC().Format(time.RFC3339)) },
	} {
		t.Run(name, func(t *testing.T) {
			w := newSpaceWorld(t)
			w.synced(t)
			w.mirror.write(jetstream.CommitOperationCreate, ticketNSID, "2", ticketJSON("open", editorDid, ""))
			w.fillSpace(t)
			rows := notifsFor(t, w.ing, ownerDid)

			listing(w)
			w.tickAndWork()

			if w.held(t) {
				t.Error("the repo is still held")
			}
			if got := notifsFor(t, w.ing, ownerDid); !reflect.DeepEqual(got, rows) {
				t.Error("a lapse changed the owner's notices")
			}
		})
	}
}

func TestAListedRepoSurvivesTheTick(t *testing.T) {
	w := newSpaceWorld(t)
	w.synced(t)
	w.lists(w.now.Add(time.Hour).UTC().Format(time.RFC3339))

	w.tickAndWork()

	if !w.held(t) {
		t.Error("the tick lapsed a repo the mirror holds")
	}
}

func TestAFailedListingLapsesNothing(t *testing.T) {
	w := newSpaceWorld(t)
	w.synced(t)
	w.mirror.listErr = errors.New("the mirror is down")

	w.tickAndWork()

	if !w.held(t) {
		t.Error("the tick lapsed a repo because the mirror couldn't list")
	}
}

func TestADroppedRepoWithoutADidDocumentIsDeletedAndAnyOtherErrorIsALapse(t *testing.T) {
	for name, test := range map[string]struct {
		knotErr error
		wiped   bool
	}{
		"the did document is gone": {fmt.Errorf("resolving %s: %w", repoDid, identity.ErrDIDNotFound), true},
		"the lookup failed":        {errors.New("the directory is down"), false},
	} {
		t.Run(name, func(t *testing.T) {
			w := newSpaceWorld(t)
			w.synced(t)
			w.mirror.write(jetstream.CommitOperationCreate, ticketNSID, "2", ticketJSON("open", editorDid, ""))
			w.fillSpace(t)

			w.mirror.listed = nil
			w.mirror.knotErr = test.knotErr
			w.tickAndWork()

			named := tablesNaming(t, w.ing, repoDid)
			if test.wiped && len(named) != 0 {
				t.Errorf("tables naming a repo whose did document is gone = %v", named)
			}
			if !test.wiped && (w.held(t) || len(notifsFor(t, w.ing, ownerDid)) != 1) {
				t.Error("a lookup that merely failed should lapse the repo and keep its notices")
			}
		})
	}
}

func TestNoticesDriveTheSync(t *testing.T) {
	w := newSpaceWorld(t)
	notices := make(chan delxrpc.SpaceNotice, 4)
	w.notices = notices
	w.synced(t)
	w.mirror.write(jetstream.CommitOperationCreate, ticketNSID, "2", ticketJSON("open", editorDid, ""))

	w.handle(delxrpc.SpaceNotice{Kind: delxrpc.SpaceChanged, Spaces: []syntax.DID{repoDid, repoDid}})
	w.work(context.Background())
	if got := len(notifsFor(t, w.ing, ownerDid)); got != 1 {
		t.Errorf("owner has %d notices after a write notice, want 1", got)
	}

	w.handle(delxrpc.SpaceNotice{Kind: delxrpc.SpaceLapsed, Spaces: []syntax.DID{repoDid}})
	if w.held(t) || len(notifsFor(t, w.ing, ownerDid)) != 1 {
		t.Error("a lapse notice should drop the copy and keep the notices")
	}

	w.handle(delxrpc.SpaceNotice{Kind: delxrpc.SpaceDeleted, Spaces: []syntax.DID{repoDid}})
	if got := tablesNaming(t, w.ing, repoDid); len(got) != 0 {
		t.Errorf("tables naming a deleted repo = %v", got)
	}
}

func TestLapseAndDeleteNoticesLeaveAPublicRepoAlone(t *testing.T) {
	w := newSpaceWorld(t)
	mustProcess(t, w.ing, ticketFrame(jetstream.CommitOperationCreate, "r1", "open", editorDid, ""))

	w.handle(delxrpc.SpaceNotice{Kind: delxrpc.SpaceLapsed, Spaces: []syntax.DID{repoDid}})
	w.handle(delxrpc.SpaceNotice{Kind: delxrpc.SpaceDeleted, Spaces: []syntax.DID{repoDid}})

	if got := deldb.GetEntity(w.ing.db, ticketUri); got.Kind == "" {
		t.Error("a notice about a repo that isn't private took its records")
	}
}

func TestAFailedFillIsTriedAgainOnTheTick(t *testing.T) {
	w := newSpaceWorld(t)
	w.synced(t)
	w.mirror.write(jetstream.CommitOperationCreate, ticketNSID, "2", ticketJSON("open", editorDid, ""))
	w.mirror.opsErr = errors.New("the mirror hiccuped")
	w.lists("")

	w.handle(delxrpc.SpaceNotice{Kind: delxrpc.SpaceChanged, Spaces: []syntax.DID{repoDid}})
	w.work(context.Background())
	w.work(context.Background())
	if got := len(notifsFor(t, w.ing, ownerDid)); got != 0 {
		t.Fatalf("owner has %d notices after a failed pull", got)
	}

	w.tickAndWork()
	if got := len(notifsFor(t, w.ing, ownerDid)); got != 1 {
		t.Errorf("owner has %d notices after the retry, want 1", got)
	}
}

func TestANameThatIsNoRecordKeyIsNeverLookedUp(t *testing.T) {
	for _, name := range []string{"", "two words", ".."} {
		w := newSpaceWorld(t)
		w.seed()
		w.mirror.put(repoManifestNSID, "self", manifestNamed(ownerDid, name))
		w.fillSpace(t)
		w.now = w.now.Add(2 * time.Hour)
		w.checkClaims(context.Background())

		if w.pocket.asked != 0 {
			t.Errorf("name %q: pocket was asked %d times for a declaration that can't exist", name, w.pocket.asked)
		}
	}
}

func TestARenameStartsItsBackoffOverFromAMinute(t *testing.T) {
	w := newSpaceWorld(t)
	delete(w.pocket.declared, ownerDid+"/my-repo")
	w.synced(t)
	ctx := context.Background()
	// the old name ends up an hour apart
	for range 8 {
		w.now = w.now.Add(time.Hour + time.Second)
		w.checkClaims(ctx)
	}

	w.mirror.write(jetstream.CommitOperationUpdate, repoManifestNSID, "self", manifestNamed(ownerDid, "new-name"))
	w.fillSpace(t)
	asked := w.pocket.asked
	w.now = w.now.Add(time.Minute + time.Second)
	w.checkClaims(ctx)

	if w.pocket.asked != asked+1 {
		t.Errorf("pocket was asked %d times a minute after the new name missed, want 1", w.pocket.asked-asked)
	}
}
