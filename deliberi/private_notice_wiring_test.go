package deliberi

import (
	"context"
	"errors"
	"log/slog"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"
	"testing/synctest"
	"time"

	"github.com/bluesky-social/indigo/atproto/auth"
	"github.com/bluesky-social/indigo/atproto/identity"
	"github.com/bluesky-social/indigo/atproto/syntax"
	"tangled.org/core/api/org_tangled"
	"tangled.org/core/deliberi/config"
	deldb "tangled.org/core/deliberi/db"
	delxrpc "tangled.org/core/deliberi/xrpc"
	"tangled.org/core/idresolver"
	"tangled.org/core/jetstream"
	"tangled.org/core/xrpc/serviceauth"
)

func startPrivateSync(s *privateSync) func() {
	ctx, cancel := context.WithCancel(context.Background())
	done := make(chan struct{})
	go func() {
		defer close(done)
		s.Run(ctx)
	}()
	synctest.Wait()
	return func() { cancel(); <-done }
}

func TestPrivateNoticeRouteDrivesWorker(t *testing.T) {
	const mirrorDid = "did:web:mirror.example"
	viewers := newViewers(t, mirrorDid, strangerDid)
	// don't put NewServiceAuth inside synctest.Test because it starts a cache goroutine that never exits
	verify := serviceauth.NewServiceAuth(slog.Default(), viewers.dir, notifAudience)
	synctest.Test(t, func(t *testing.T) {
		w := newSpaceWorld(t)
		w.mirror.put(repoManifestNSID, "self", manifestJSON(ownerDid))
		w.mirror.put(collaboratorNSID, collabDid, `{}`)
		notices := make(chan delxrpc.SpaceNotice, 1)
		w.notices = notices
		x := &delxrpc.Xrpc{
			DB:           w.ing.db,
			Logger:       w.logger,
			Config:       &config.Config{MirrorDid: mirrorDid},
			SpaceNotices: notices,
			ServiceAuth:  verify,
		}
		router := x.Router()
		defer startPrivateSync(w.privateSync)()

		post := func(did, nsid, body string, status int) {
			t.Helper()
			lxm := syntax.NSID(nsid)
			token, err := auth.SignServiceAuth(syntax.DID(did), notifAudience, time.Minute, &lxm, viewers.keys[did])
			if err != nil {
				t.Fatal(err)
			}
			req := httptest.NewRequest(http.MethodPost, "/"+nsid, strings.NewReader(body))
			req.Header.Set("Authorization", "Bearer "+token)
			res := httptest.NewRecorder()
			router.ServeHTTP(res, req)
			if res.Code != status {
				t.Fatalf("%s from %s: status %d, want %d (%s)", nsid, did, res.Code, status, res.Body)
			}
			synctest.Wait()
		}
		watermark := func(phase, want string) {
			t.Helper()
			if got, err := deldb.GetWatermark(w.ing.db, repoDid); err != nil || got != want {
				t.Fatalf("%s: worker watermark = %q (%v), want %q", phase, got, err, want)
			}
		}
		const grant = org_tangled.KnotNotifyLeaseGrantedNSID
		const spaces = `{"spaces":["` + repoDid + `"]}`
		const space = `{"space":"` + repoDid + `"}`
		post(strangerDid, grant, spaces, http.StatusForbidden)
		watermark("unrelated service", "")
		tip := w.mirror.tip
		post(mirrorDid, grant, spaces, http.StatusOK)
		watermark("lease granted", tip)
		wantRecipients(t, w.ing)

		rev := w.mirror.write(jetstream.CommitOperationCreate, ticketNSID, "1", ticketJSON("open", editorDid, ""))
		post(mirrorDid, org_tangled.SpaceNotifyWriteNSID, space, http.StatusOK)
		watermark("write", rev)
		wantRecipients(t, w.ing, ownerDid, collabDid)

		post(mirrorDid, org_tangled.KnotNotifyLeaseLapsedNSID, spaces, http.StatusOK)
		watermark("lease lapsed", "")
		wantRecipients(t, w.ing, ownerDid, collabDid)

		post(mirrorDid, org_tangled.SpaceNotifySpaceDeletedNSID, space, http.StatusOK)
		if private, err := deldb.IsPrivate(w.ing.db, repoDid); err != nil || private {
			t.Fatalf("deleted: private = %v (%v), want false", private, err)
		}
		wantRecipients(t, w.ing)
	})
}

func TestPrivateSyncRetriesNotifyRegistrationEachTick(t *testing.T) {
	synctest.Test(t, func(t *testing.T) {
		w := newSpaceWorld(t)
		calls := 0
		w.registerNotify = func(context.Context) (bool, error) {
			calls++
			if calls == 1 {
				return false, errors.New("mirror offline")
			}
			return calls == 2, nil
		}
		defer startPrivateSync(w.privateSync)()
		if calls != 1 {
			t.Errorf("registration calls at startup = %d, want 1", calls)
		}
		for want := 2; want <= 3; want++ {
			time.Sleep(tickEvery)
			synctest.Wait()
			if calls != want {
				t.Errorf("registration calls after %d ticks = %d, want %d", want-1, calls, want)
			}
		}
	})
}

func TestPrivateSyncCatchesUpAfterRegistrationIsRecreated(t *testing.T) {
	t.Run("fresh registration", func(t *testing.T) { testRegistrationCatchUp(t, false) })
	t.Run("lost response", func(t *testing.T) { testRegistrationCatchUp(t, true) })
}

func testRegistrationCatchUp(t *testing.T, loseResponse bool) {
	t.Helper()
	synctest.Test(t, func(t *testing.T) {
		w := newSpaceWorld(t)
		w.lists("")
		w.mirror.put(repoManifestNSID, "self", manifestJSON(ownerDid))
		w.mirror.put(collaboratorNSID, collabDid, `{}`)
		registered, reachable := false, true
		loseNextResponse := false
		w.registerNotify = func(context.Context) (bool, error) {
			if !reachable {
				return false, errors.New("mirror offline")
			}
			created := !registered
			registered = true
			if loseNextResponse {
				loseNextResponse = false
				return false, context.DeadlineExceeded
			}
			return created, nil
		}
		defer startPrivateSync(w.privateSync)()
		if !registered || !w.held(t) {
			t.Fatal("startup didn't register and sync the repo")
		}

		registered = false
		rev := w.mirror.write(jetstream.CommitOperationCreate, ticketNSID, "1", ticketJSON("open", editorDid, ""))
		tick := func() {
			time.Sleep(tickEvery)
			synctest.Wait()
		}
		wantRecipients(t, w.ing)
		if loseResponse {
			loseNextResponse = true
			tick()
			if !registered {
				t.Fatal("mirror didn't accept the registration before losing the response")
			}
			wantRecipients(t, w.ing)

			reachable = false
			tick()
			wantRecipients(t, w.ing)
			reachable = true
		}

		w.mirror.listErr = errors.New("listing temporarily unavailable")
		tick()
		if !registered {
			t.Fatal("didn't re-register after reconnecting")
		}
		wantRecipients(t, w.ing)

		w.mirror.listErr = nil
		tick()
		if got, err := deldb.GetWatermark(w.ing.db, repoDid); err != nil || got != rev {
			t.Fatalf("after re-registering: watermark = %q (%v), want missed write %q", got, err, rev)
		}
		wantRecipients(t, w.ing, ownerDid, collabDid)

		const email = "owner@example.com"
		enableTestEmail(t, w.ing.db, ownerDid, email)
		sender := &sentMail{}
		digest := NewDispatcher(w.ing.db, sender, config.ResendConfig{}, "https://tangled.test",
			idresolver.NewMockResolver(identity.NewMockDirectory()), w.logger, true)
		tid, err := syntax.ParseTID(rev)
		if err != nil {
			t.Fatal(err)
		}
		cutoff := tid.Time().Add(time.Minute)
		if err := digest.sendPending(context.Background(), ownerDid, cutoff); err != nil {
			t.Fatal(err)
		}
		if len(sender.sent) != 1 || sender.sent[0].To != email || !strings.Contains(sender.sent[0].Subject, "the ticket") {
			t.Fatalf("sent %v, want one email to the owner about the missed ticket", sender.sent)
		}

		calls := w.mirror.opsCalls
		tick()
		if w.mirror.opsCalls != calls {
			t.Error("an unchanged registration pulled the repo again")
		}
		if err := digest.sendPending(context.Background(), ownerDid, cutoff); err != nil || len(sender.sent) != 1 {
			t.Fatalf("after unchanged registration: %d emails (%v), want only one", len(sender.sent), err)
		}
	})
}
