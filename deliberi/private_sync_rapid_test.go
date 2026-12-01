package deliberi

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"log/slog"
	"maps"
	"os"
	"path/filepath"
	"strings"
	"sync"
	"testing"
	"testing/synctest"
	"time"

	"github.com/bluesky-social/indigo/atproto/syntax"
	"pgregory.net/rapid"

	"tangled.org/core/api/org_tangled"
	deldb "tangled.org/core/deliberi/db"
	delxrpc "tangled.org/core/deliberi/xrpc"
	"tangled.org/core/jetstream"
	"tangled.org/core/log"
	"tangled.org/core/pbt"
)

const (
	elsewhereDid = syntax.DID("did:plc:elsewhere")
	notADid      = "not-a-did"
	badName      = "two words"
)

var (
	modelOwners = []string{ownerDid, otherDid, notADid}
	modelNames  = []string{"my-repo", "My-Repo", "renamed", badName}
	modelKinds  = []delxrpc.SpaceNoticeKind{delxrpc.SpaceChanged, delxrpc.SpaceLapsed, delxrpc.SpaceDeleted}
	knotDown    = errors.New("the knot refused the mirror")
)

func modelBackoff(n int) time.Duration {
	wait := time.Minute
	for range n - 1 {
		wait = min(2*wait, time.Hour)
	}
	return wait
}

// the worker runs in its own goroutine, so every access holds mu
type modelMirror struct {
	mu   sync.Mutex
	fake fakeSpaceMirror
	// the next listing waits on hold, so notices can queue up behind a tick
	hold      chan struct{}
	ops, gone []time.Time
}

func (m *modelMirror) do(f func(*fakeSpaceMirror)) {
	m.mu.Lock()
	defer m.mu.Unlock()
	f(&m.fake)
}

func (m *modelMirror) KnotOf(ctx context.Context, repo syntax.DID) (syntax.DID, error) {
	m.mu.Lock()
	defer m.mu.Unlock()
	return m.fake.KnotOf(ctx, repo)
}

func (m *modelMirror) RepoGone(ctx context.Context, repo syntax.DID) (bool, error) {
	m.mu.Lock()
	defer m.mu.Unlock()
	m.gone = append(m.gone, time.Now())
	return m.fake.RepoGone(ctx, repo)
}

func (m *modelMirror) Tip(ctx context.Context, knot, repo syntax.DID) (string, error) {
	m.mu.Lock()
	defer m.mu.Unlock()
	return m.fake.Tip(ctx, knot, repo)
}

func (m *modelMirror) Collections(ctx context.Context, knot, repo syntax.DID) ([]string, error) {
	m.mu.Lock()
	defer m.mu.Unlock()
	return m.fake.Collections(ctx, knot, repo)
}

func (m *modelMirror) Records(ctx context.Context, knot, repo syntax.DID, collection, cursor string) (recordsPage, error) {
	m.mu.Lock()
	defer m.mu.Unlock()
	return m.fake.Records(ctx, knot, repo, collection, cursor)
}

func (m *modelMirror) Record(ctx context.Context, knot, repo syntax.DID, cid string) (json.RawMessage, error) {
	m.mu.Lock()
	defer m.mu.Unlock()
	return m.fake.Record(ctx, knot, repo, cid)
}

func (m *modelMirror) Ops(ctx context.Context, knot, repo syntax.DID, since, cursor string) (*org_tangled.SpaceListRepoOps_Output, error) {
	m.mu.Lock()
	defer m.mu.Unlock()
	m.ops = append(m.ops, time.Now())
	return m.fake.Ops(ctx, knot, repo, since, cursor)
}

func (m *modelMirror) PrivateRepos(ctx context.Context, cursor string) (*org_tangled.TempRepoListPrivateRepos_Output, error) {
	m.mu.Lock()
	hold := m.hold
	m.hold = nil
	m.mu.Unlock()
	if hold != nil {
		<-hold
	}
	m.mu.Lock()
	defer m.mu.Unlock()
	return m.fake.PrivateRepos(ctx, cursor)
}

type modelPocket struct {
	mu    sync.Mutex
	fake  fakeDeclarations
	asked []time.Time
}

func (p *modelPocket) Declaration(ctx context.Context, owner syntax.DID, slug string) (syntax.DID, error) {
	p.mu.Lock()
	defer p.mu.Unlock()
	p.asked = append(p.asked, time.Now())
	return p.fake.Declaration(ctx, owner, slug)
}

type modelOp struct {
	rev         string
	ticket      bool
	owner, name string
}

type syncModel struct {
	t0, now    time.Time
	lastResync time.Time

	tip, owner, name string
	ops              []modelOp
	listed, listErr  bool
	expires          time.Time
	down             bool
	once             error
	gone             string
	declared         map[string]syntax.DID
	pocketDown       bool

	known                     bool
	watermark                 string
	dbOwner, dbName           string
	claimedOwner, claimedSlug string
	claimRetry                int64
	notified                  map[string]int

	dirty, failed bool
	failures      int
	retryAt       time.Time
	looked        time.Time
	missed        map[string]int

	wantOps, wantGone, wantAsked []time.Time
}

func (m *syncModel) held() bool {
	return m.listed && (m.expires.IsZero() || m.expires.After(m.now))
}

func (m *syncModel) claimed() bool {
	return m.known && m.dbOwner != "" && m.claimedOwner == m.dbOwner && m.claimedSlug == strings.ToLower(m.dbName)
}

func (m *syncModel) forgive() {
	m.failed, m.failures = false, 0
}

// a dropped copy takes its claim's backoff with it
func (m *syncModel) lapse() {
	m.dirty, m.failed = false, false
	clear(m.missed)
	if m.known {
		m.watermark, m.dbOwner, m.dbName = "", "", ""
		m.claimedOwner, m.claimedSlug, m.claimRetry = "", "", 0
	}
}

func (m *syncModel) wipe() {
	known := m.known
	m.lapse()
	if known {
		m.known = false
		clear(m.notified)
	}
}

func (m *syncModel) pruneNonMembers() {
	for did := range m.notified {
		if did != m.dbOwner {
			delete(m.notified, did)
		}
	}
}

func (m *syncModel) answer() error {
	if m.down {
		return knotDown
	}
	err := m.once
	m.once = nil
	return err
}

func (m *syncModel) checkClaim() {
	if m.dbOwner == "" || m.dbOwner == notADid {
		return
	}
	slug := strings.ToLower(m.dbName)
	if slug == badName {
		m.claimRetry = m.now.Add(time.Hour).Unix()
		return
	}
	m.wantAsked = append(m.wantAsked, m.now)
	if m.pocketDown {
		return
	}
	key := m.dbOwner + "/" + slug
	if m.declared[key] == repoDid {
		delete(m.missed, key)
		m.claimedOwner, m.claimedSlug, m.claimRetry = m.dbOwner, slug, 0
		return
	}
	m.missed[key]++
	m.claimRetry = m.now.Add(modelBackoff(m.missed[key])).Unix()
}

func (m *syncModel) claim() {
	if !m.claimed() {
		m.checkClaim()
	}
}

// a bootstrap marks the space private before applying records, so failing still leaves it known
func (m *syncModel) bootstrap() bool {
	m.known = true
	m.lapse()
	m.dbOwner, m.dbName = m.owner, m.name
	switch err := m.answer(); {
	case errors.Is(err, errSpaceNotFound):
		m.lapse()
		return true
	case err != nil:
		return false
	}
	m.pruneNonMembers()
	m.watermark = m.tip
	m.claim()
	return m.pull()
}

func (m *syncModel) pull() bool {
	switch err := m.answer(); {
	case errors.Is(err, errSpaceNotFound):
		m.lapse()
		return true
	case errors.Is(err, errSinceTooOld):
		m.lapse()
		return m.bootstrap()
	case err != nil:
		return false
	}
	manifest, checked := false, false
	check := func() {
		if manifest && !checked {
			checked = true
			m.claim()
		}
	}
	for _, op := range m.ops {
		if op.rev <= m.watermark {
			continue
		}
		if op.ticket {
			check()
			if m.claimed() {
				m.notified[m.dbOwner]++
			}
			continue
		}
		was := m.dbOwner
		m.dbOwner, m.dbName = op.owner, op.name
		if was != "" && was != m.dbOwner {
			m.pruneNonMembers()
		}
		manifest = true
	}
	check()
	m.watermark = m.tip
	return true
}

func (m *syncModel) work() {
	if !m.dirty {
		return
	}
	m.dirty = false
	m.wantOps = append(m.wantOps, m.now)
	fill := m.pull
	if m.watermark == "" {
		fill = m.bootstrap
	}
	if fill() {
		m.forgive()
		return
	}
	m.failed = true
	m.failures++
	m.retryAt = m.now.Add(modelBackoff(m.failures))
}

func (m *syncModel) handle(kind delxrpc.SpaceNoticeKind) {
	m.forgive()
	switch kind {
	case delxrpc.SpaceChanged:
		m.dirty = true
	case delxrpc.SpaceLapsed:
		m.lapse()
	case delxrpc.SpaceDeleted:
		m.wipe()
	}
}

func (m *syncModel) recall() {
	if m.listErr {
		return
	}
	held := m.held()
	if m.known && !held && (m.watermark != "" || m.now.Sub(m.looked) >= time.Hour) {
		m.looked = m.now
		m.forgive()
		m.wantGone = append(m.wantGone, m.now)
		switch {
		case m.gone == "yes":
			m.wipe()
		case m.watermark != "":
			m.lapse()
		}
	}
	if m.lastResync.IsZero() || !m.now.Before(m.lastResync.Add(time.Hour)) {
		m.dirty = m.dirty || held
		m.lastResync = m.now
	}
}

func (m *syncModel) tick() {
	m.recall()
	if m.known && m.watermark != "" && m.dbOwner != "" && m.claimRetry <= m.now.Unix() && !m.claimed() {
		m.checkClaim()
	}
	if m.failed && !m.now.Before(m.retryAt) {
		m.dirty, m.failed = true, false
	}
	m.work()
}

func (m *syncModel) nextTick() time.Time {
	return m.t0.Add((m.now.Sub(m.t0)/time.Minute + 1) * time.Minute)
}

func (m *syncModel) advance(to time.Time) {
	for next := m.nextTick(); !next.After(to); next = m.nextTick() {
		m.now = next
		m.tick()
	}
	m.now = to
}

type modelWorld struct {
	*syncModel
	w       *privateSync
	mirror  *modelMirror
	pocket  *modelPocket
	notices chan delxrpc.SpaceNotice
}

func startModel(t *rapid.T, path string) *modelWorld {
	discard := slog.New(slog.NewTextHandler(io.Discard, nil))
	db, err := deldb.Make(log.IntoContext(context.Background(), discard), path)
	if err != nil {
		t.Fatalf("open db: %v", err)
	}
	t.Cleanup(func() { db.Close() })

	m := &syncModel{t0: time.Now(), now: time.Now(), gone: "no", notified: map[string]int{}, missed: map[string]int{}, declared: map[string]syntax.DID{}}
	mw := &modelWorld{syncModel: m, mirror: &modelMirror{}, pocket: &modelPocket{fake: fakeDeclarations{declared: map[string]syntax.DID{}}}, notices: make(chan delxrpc.SpaceNotice, 4)}
	m.owner = rapid.SampledFrom(modelOwners).Draw(t, "owner")
	m.name = rapid.SampledFrom(modelNames).Draw(t, "name")
	m.tip = nextRev()
	mw.mirror.fake.tip = m.tip
	mw.mirror.fake.put(repoManifestNSID, "self", manifestNamed(m.owner, m.name))
	if rapid.Bool().Draw(t, "declared") {
		m.declared[m.owner+"/"+strings.ToLower(m.name)] = repoDid
		mw.pocket.fake.declared[m.owner+"/"+strings.ToLower(m.name)] = repoDid
	}
	mw.listing(rapid.SampledFrom([]string{"listed", "unlisted", "broken"}).Draw(t, "listing"))

	ing := NewIngester(db, fakeBobbin{}, "ws://hydrant/subscribe", discard)
	mw.w = newPrivateSync(ing, mw.mirror, mw.pocket)
	mw.w.notices = mw.notices
	m.recall()
	m.work()

	ctx, cancel := context.WithCancel(context.Background())
	done := make(chan struct{})
	go func() {
		defer close(done)
		mw.w.Run(ctx)
	}()
	t.Cleanup(func() {
		cancel()
		<-done
	})
	synctest.Wait()
	return mw
}

func (mw *modelWorld) listing(kind string) {
	m := mw.syncModel
	m.listed, m.listErr, m.expires = kind != "unlisted", kind == "broken", time.Time{}
	switch kind {
	case "expires soon":
		m.expires = m.now.Add(90 * time.Second)
	case "expired":
		m.expires = m.now
	}
	mw.mirror.do(func(f *fakeSpaceMirror) {
		f.listed, f.listErr = nil, nil
		if m.listErr {
			f.listErr = errors.New("the mirror is down")
		}
		if m.listed {
			view := &org_tangled.SpaceListSpaces_SpaceView{Uri: repoDid}
			if !m.expires.IsZero() {
				at := m.expires.UTC().Format(time.RFC3339)
				view.ExpiresAt = &at
			}
			f.listed = []*org_tangled.SpaceListSpaces_SpaceView{view}
		}
	})
}

func (mw *modelWorld) send(kinds []delxrpc.SpaceNoticeKind) {
	for _, kind := range kinds {
		mw.notices <- delxrpc.SpaceNotice{Kind: kind, Spaces: []syntax.DID{repoDid}}
	}
}

func (m *syncModel) since(times []time.Time) []time.Duration {
	out := make([]time.Duration, len(times))
	for n, at := range times {
		out[n] = at.Sub(m.t0)
	}
	return out
}

func sameTimes(got, want []time.Time) bool {
	if len(got) != len(want) {
		return false
	}
	for n := range got {
		if !got[n].Equal(want[n]) {
			return false
		}
	}
	return true
}

// bootstrap, since-too-old, and pages call Ops at the same instant while work logs once
func instants(times []time.Time) []time.Time {
	var out []time.Time
	for _, at := range times {
		if len(out) == 0 || !out[len(out)-1].Equal(at) {
			out = append(out, at)
		}
	}
	return out
}

func (mw *modelWorld) check(t *rapid.T) {
	t.Helper()
	m, db := mw.syncModel, mw.w.ing.db
	if !time.Now().Equal(m.now) {
		t.Fatalf("the clock reads %v, the model %v", time.Since(m.t0), m.now.Sub(m.t0))
	}
	mw.mirror.mu.Lock()
	ops, gone := instants(mw.mirror.ops), mw.mirror.gone
	mw.mirror.ops, mw.mirror.gone = nil, nil
	mw.mirror.mu.Unlock()
	mw.pocket.mu.Lock()
	asked := mw.pocket.asked
	mw.pocket.asked = nil
	mw.pocket.mu.Unlock()
	if want := instants(m.wantOps); !sameTimes(ops, want) {
		t.Fatalf("filled at %v, model says %v", m.since(ops), m.since(want))
	}
	if !sameTimes(gone, m.wantGone) {
		t.Fatalf("looked up the did document at %v, model says %v", m.since(gone), m.since(m.wantGone))
	}
	if !sameTimes(asked, m.wantAsked) {
		t.Fatalf("asked pocket at %v, model says %v", m.since(asked), m.since(m.wantAsked))
	}
	m.wantOps, m.wantGone, m.wantAsked = nil, nil, nil

	if private, err := deldb.IsPrivate(db, repoDid); err != nil || private != m.known {
		t.Fatalf("private %v (%v), model says %v", private, err, m.known)
	}
	if mark, err := deldb.GetWatermark(db, repoDid); err != nil || mark != m.watermark {
		t.Fatalf("watermark %q (%v), model says %q", mark, err, m.watermark)
	}
	if claimed, err := deldb.IsClaimed(db, repoDid); err != nil || claimed != m.claimed() {
		t.Fatalf("claimed %v (%v), model says %v", claimed, err, m.claimed())
	}
	if m.known {
		var retry int64
		if err := db.QueryRow(`select claim_retry_at from private_spaces where repo_did = ?`, repoDid).Scan(&retry); err != nil || retry != m.claimRetry {
			t.Fatalf("claim retried at %d (%v), model says %d", retry, err, m.claimRetry)
		}
	}
	rows, err := db.Query(`select recipient_did, count(*) from notifications where repo_did = ? group by recipient_did`, repoDid)
	if err != nil {
		t.Fatalf("notifications: %v", err)
	}
	got := map[string]int{}
	for rows.Next() {
		var did string
		var n int
		if err := rows.Scan(&did, &n); err != nil {
			t.Fatalf("notifications: %v", err)
		}
		got[did] = n
	}
	rows.Close()
	if !maps.Equal(got, m.notified) {
		t.Fatalf("notices per recipient %v, model says %v", got, m.notified)
	}
}

// the worker's real loop runs in a synctest bubble, so its own minute ticker
// drives it and the model only says what should have happened
func TestPrivateSyncMatchesItsModel(t *testing.T) {
	dir := t.TempDir()
	template := filepath.Join(dir, "template.db")
	db, err := deldb.Make(log.IntoContext(context.Background(), slog.New(slog.NewTextHandler(io.Discard, nil))), template)
	if err != nil {
		t.Fatal(err)
	}
	db.Close()
	empty, err := os.ReadFile(template)
	if err != nil {
		t.Fatal(err)
	}

	cases := 0
	pbt.Check(t, 20, func(t *rapid.T) {
		cases++
		path := filepath.Join(dir, fmt.Sprintf("%d.db", cases))
		if err := os.WriteFile(path, empty, 0o600); err != nil {
			t.Fatal(err)
		}
		rapid.SyncTest(t, func(t *rapid.T) {
			mw := startModel(t, path)
			m := mw.syncModel
			tickets := 0
			actions := pbt.Weighted(pbt.Actions{
				"": mw.check,
				"wait": func(t *rapid.T) {
					wait := rapid.SampledFrom([]time.Duration{time.Second, 30 * time.Second, time.Minute, 2 * time.Minute, 7 * time.Minute, time.Hour, 2 * time.Hour}).Draw(t, "wait")
					m.advance(m.now.Add(wait))
					time.Sleep(wait)
					synctest.Wait()
				},
				"notice": func(t *rapid.T) {
					kind := rapid.SampledFrom(modelKinds).Draw(t, "kind")
					m.handle(kind)
					m.work()
					mw.send([]delxrpc.SpaceNoticeKind{kind})
					synctest.Wait()
				},
				"batch": func(t *rapid.T) {
					kinds := rapid.SliceOfN(rapid.SampledFrom(modelKinds), 2, 3).Draw(t, "kinds")
					next := m.nextTick()
					m.advance(next)
					for _, kind := range kinds {
						m.handle(kind)
					}
					m.work()
					hold := make(chan struct{})
					mw.mirror.mu.Lock()
					mw.mirror.hold = hold
					mw.mirror.mu.Unlock()
					time.Sleep(next.Sub(time.Now()))
					synctest.Wait()
					mw.send(kinds)
					close(hold)
					synctest.Wait()
				},
				"ticket": func(t *rapid.T) {
					pbt.OnlyIf(t, tickets < 4, "enough tickets")
					tickets++
					mw.mirror.do(func(f *fakeSpaceMirror) {
						rev := f.write(jetstream.CommitOperationCreate, ticketNSID, fmt.Sprintf("t%d", tickets), ticketJSON("open", editorDid, ""))
						m.ops, m.tip = append(m.ops, modelOp{rev: rev, ticket: true}), rev
					})
				},
				"manifest": func(t *rapid.T) {
					owner := rapid.SampledFrom(modelOwners).Draw(t, "owner")
					name := rapid.SampledFrom(modelNames).Draw(t, "name")
					mw.mirror.do(func(f *fakeSpaceMirror) {
						rev := f.write(jetstream.CommitOperationUpdate, repoManifestNSID, "self", manifestNamed(owner, name))
						m.ops, m.tip = append(m.ops, modelOp{rev: rev, owner: owner, name: name}), rev
					})
					m.owner, m.name = owner, name
				},
				"listing": func(t *rapid.T) {
					mw.listing(rapid.SampledFrom([]string{"listed", "unlisted", "expires soon", "expired", "broken"}).Draw(t, "listing"))
				},
				"knot": func(t *rapid.T) {
					state := rapid.SampledFrom([]string{"up", "down", "space not found", "since too old"}).Draw(t, "knot")
					mw.mirror.do(func(f *fakeSpaceMirror) {
						switch state {
						case "up":
							m.down, f.opsDown = false, nil
						case "down":
							m.down, f.opsDown = true, knotDown
						case "space not found":
							m.once, f.opsErr = errSpaceNotFound, errSpaceNotFound
						case "since too old":
							m.once, f.opsErr = errSinceTooOld, errSinceTooOld
						}
					})
				},
				"gone": func(t *rapid.T) {
					m.gone = rapid.SampledFrom([]string{"no", "yes", "lookup fails"}).Draw(t, "gone")
					mw.mirror.do(func(f *fakeSpaceMirror) {
						f.gone, f.goneErr = m.gone == "yes", nil
						if m.gone == "lookup fails" {
							f.goneErr = errors.New("the directory is down")
						}
					})
				},
				"declare": func(t *rapid.T) {
					key := rapid.SampledFrom(modelOwners).Draw(t, "owner") + "/" + strings.ToLower(rapid.SampledFrom(modelNames).Draw(t, "name"))
					to := rapid.SampledFrom([]syntax.DID{repoDid, elsewhereDid, ""}).Draw(t, "declares")
					mw.pocket.mu.Lock()
					defer mw.pocket.mu.Unlock()
					if to == "" {
						delete(m.declared, key)
						delete(mw.pocket.fake.declared, key)
					} else {
						m.declared[key], mw.pocket.fake.declared[key] = to, to
					}
				},
				"pocket": func(t *rapid.T) {
					m.pocketDown = rapid.Bool().Draw(t, "pocket down")
					mw.pocket.mu.Lock()
					defer mw.pocket.mu.Unlock()
					mw.pocket.fake.err = nil
					if m.pocketDown {
						mw.pocket.fake.err = errors.New("pocket is down")
					}
				},
			}, map[string]int{"wait": 4, "notice": 2, "ticket": 2, "manifest": 2, "knot": 2})

			for range pbt.Scale(5, 20) {
				t.Repeat(pbt.Swarm(t, actions, 0.85))
			}
		})
	})
}
