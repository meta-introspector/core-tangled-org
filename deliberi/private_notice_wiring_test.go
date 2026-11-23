package deliberi

import (
	"context"
	"log/slog"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"
	"testing/synctest"
	"time"

	"github.com/bluesky-social/indigo/atproto/auth"
	"github.com/bluesky-social/indigo/atproto/syntax"
	"tangled.org/core/api/org_tangled"
	"tangled.org/core/deliberi/config"
	deldb "tangled.org/core/deliberi/db"
	delxrpc "tangled.org/core/deliberi/xrpc"
	"tangled.org/core/jetstream"
	"tangled.org/core/xrpc/serviceauth"
)

func TestPrivateNoticeRouteDrivesWorker(t *testing.T) {
	const mirrorDid = "did:web:mirror.example"
	viewers := newViewers(t, mirrorDid, strangerDid)
	// keep outside synctest.Test because NewServiceAuth starts a cache goroutine that never exits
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
		ctx, cancel := context.WithCancel(context.Background())
		done := make(chan struct{})
		go func() {
			defer close(done)
			w.Run(ctx)
		}()
		defer func() { cancel(); <-done }()
		synctest.Wait()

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
