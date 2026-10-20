package xrpc

import (
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"path/filepath"
	"slices"
	"sync"
	"testing"
	"time"

	"github.com/bluesky-social/indigo/atproto/syntax"
	"tangled.org/core/api/org_tangled"
	"tangled.org/core/spindle/db"
	"tangled.org/core/spindle/quota"
)

type inviteReply struct {
	Code      string `json:"code"`
	ExpiresAt string `json:"expiresAt"`
}

func mint(t *testing.T, x *Xrpc, actor syntax.DID) inviteReply {
	t.Helper()
	w := allowListCall(x, x.CreateInviteCode, actor, http.MethodPost, org_tangled.TempServerCreateInviteCodeNSID, []byte(`{"useCount":1}`))
	if w.Code != http.StatusOK {
		t.Fatalf("mint as %s = %d: %s", actor, w.Code, w.Body.String())
	}
	var out inviteReply
	if err := json.Unmarshal(w.Body.Bytes(), &out); err != nil {
		t.Fatal(err)
	}
	return out
}

func redeem(x *Xrpc, actor syntax.DID, code string) *httptest.ResponseRecorder {
	body, _ := json.Marshal(org_tangled.TempServerRedeemInviteCode_Input{Code: code})
	return allowListCall(x, x.RedeemInviteCode, actor, http.MethodPost, org_tangled.TempServerRedeemInviteCodeNSID, body)
}

func inviteTag(t *testing.T, w *httptest.ResponseRecorder) string {
	t.Helper()
	var out struct {
		Error string `json:"error"`
	}
	if err := json.Unmarshal(w.Body.Bytes(), &out); err != nil {
		t.Fatalf("decode %q: %v", w.Body.String(), err)
	}
	return out.Error
}

func TestAdminRoutesShouldRefuseNonAdminsAndAcceptListedAdmins(t *testing.T) {
	x, d, _, _ := newAllowListXrpc(t)
	x.Config.Server.Admins = []string{"did:plc:coadmin"}
	x.QuotaStore = db.NewQuotaStore(d, quota.Defaults{})
	x.Wiper = &fakeRepoWiper{}
	stranger := syntax.DID("did:plc:stranger")
	coadmin := syntax.DID("did:plc:coadmin")

	type call struct {
		handler func(http.ResponseWriter, *http.Request)
		method  string
		nsid    string
		body    []byte
	}
	reads := []call{
		{x.AllowListList, http.MethodGet, org_tangled.TempSpindleAllowListListNSID, nil},
		{x.ListLimits, http.MethodGet, org_tangled.TempSpindleQuotaListNSID, nil},
		{x.GetUsage, http.MethodGet, org_tangled.TempSpindleQuotaUsageNSID, nil},
		{x.ListBans, http.MethodGet, org_tangled.TempSpindleModerationListBansNSID, nil},
		{x.CreateInviteCode, http.MethodPost, org_tangled.TempServerCreateInviteCodeNSID, []byte(`{"useCount":1}`)},
	}
	writes := []call{
		{x.AllowListAdd, http.MethodPost, org_tangled.TempSpindleAllowListAddNSID, []byte(`{"did":"did:plc:nel"}`)},
		{x.AllowListRemove, http.MethodPost, org_tangled.TempSpindleAllowListRemoveNSID, []byte(`{"did":"did:plc:nel"}`)},
		{x.SetLimit, http.MethodPost, org_tangled.TempSpindleQuotaSetNSID, []byte(`{}`)},
		{x.UnsetLimit, http.MethodPost, org_tangled.TempSpindleQuotaUnsetNSID, []byte(`{}`)},
		{x.GetLimit, http.MethodGet, org_tangled.TempSpindleQuotaGetNSID, nil},
		{x.Ban, http.MethodPost, org_tangled.TempSpindleModerationBanNSID, []byte(`{}`)},
		{x.Unban, http.MethodPost, org_tangled.TempSpindleModerationUnbanNSID, []byte(`{}`)},
		{x.GetBan, http.MethodGet, org_tangled.TempSpindleModerationGetBanNSID, nil},
	}

	for _, c := range slices.Concat(reads, writes) {
		if w := allowListCall(x, c.handler, stranger, c.method, c.nsid, c.body); w.Code != http.StatusUnauthorized {
			t.Errorf("stranger on %s = %d: %s", c.nsid, w.Code, w.Body.String())
		}
	}
	for _, c := range reads {
		if w := allowListCall(x, c.handler, coadmin, c.method, c.nsid, c.body); w.Code != http.StatusOK {
			t.Errorf("admins entry on %s = %d: %s", c.nsid, w.Code, w.Body.String())
		}
	}
}

func TestInviteShouldAdmitAStrangerOnce(t *testing.T) {
	x, d, _, owner := newAllowListXrpc(t)
	f := &fakeBackfill{}
	x.Backfill = f
	x.Config.Server.Hostname = "spindle.example.com"
	stranger := syntax.DID("did:plc:stranger")
	second := syntax.DID("did:plc:second")

	invite := mint(t, x, owner)
	if len(invite.Code) != 32 || invite.ExpiresAt == "" {
		t.Fatalf("invite = %+v", invite)
	}
	if _, err := time.Parse(time.RFC3339, invite.ExpiresAt); err != nil {
		t.Fatalf("expiresAt %q: %v", invite.ExpiresAt, err)
	}

	if w := redeem(x, stranger, invite.Code); w.Code != http.StatusOK {
		t.Fatalf("redeem = %d: %s", w.Code, w.Body.String())
	}
	if listed, _ := db.AllowlistContains(d, stranger); !listed {
		t.Fatal("a redeemed invite didn't allow-list the caller")
	}
	if enrolled, err := db.Enrolls(d, &x.Config.Server, stranger); err != nil || !enrolled {
		t.Fatalf("Enrolls = %v, %v after redeeming", enrolled, err)
	}
	if len(f.tracked) != 1 || f.tracked[0] != stranger {
		t.Fatalf("backfill tracked %v, want the redeemer", f.tracked)
	}

	w := redeem(x, second, invite.Code)
	if w.Code != http.StatusBadRequest || inviteTag(t, w) != "InviteNotFound" {
		t.Fatalf("second redeem = %d: %s", w.Code, w.Body.String())
	}
	if listed, _ := db.AllowlistContains(d, second); listed {
		t.Fatal("a spent code admitted a second account")
	}
}

func TestInviteShouldBeRefusedWhenUnknownOrExpired(t *testing.T) {
	x, _, _, owner := newAllowListXrpc(t)
	now := time.Unix(1_800_000_000, 0)
	x.Now = func() time.Time { return now }
	stranger := syntax.DID("did:plc:stranger")

	if w := redeem(x, stranger, "nope"); w.Code != http.StatusBadRequest || inviteTag(t, w) != "InviteNotFound" {
		t.Fatalf("unknown code = %d: %s", w.Code, w.Body.String())
	}

	stale := mint(t, x, owner)
	now = now.Add(inviteTTL)
	if w := redeem(x, stranger, stale.Code); w.Code != http.StatusBadRequest || inviteTag(t, w) != "InviteNotFound" {
		t.Fatalf("expired code = %d: %s", w.Code, w.Body.String())
	}

	// minting again sweeps the dead row
	now = now.Add(time.Second)
	mint(t, x, owner)
	var n int
	if err := x.Db.QueryRow(`select count(*) from invite_codes where code = ?`, stale.Code).Scan(&n); err != nil || n != 0 {
		t.Fatalf("expired code rows = %d, %v after a mint", n, err)
	}

	fresh := mint(t, x, owner)
	now = now.Add(inviteTTL - time.Second)
	if w := redeem(x, stranger, fresh.Code); w.Code != http.StatusOK {
		t.Fatalf("code one second before expiry = %d: %s", w.Code, w.Body.String())
	}
}

func TestInviteConcurrentRedeemsShouldHaveOneWinner(t *testing.T) {
	x, d, _, owner := newAllowListXrpc(t)
	invite := mint(t, x, owner)

	const racers = 16
	codes := make([]int, racers)
	var wg sync.WaitGroup
	for i := range racers {
		wg.Add(1)
		go func() {
			defer wg.Done()
			did := syntax.DID("did:plc:racer" + string(rune('a'+i)))
			codes[i] = redeem(x, did, invite.Code).Code
		}()
	}
	wg.Wait()

	wins := 0
	for _, code := range codes {
		if code == http.StatusOK {
			wins++
		}
	}
	if wins != 1 {
		t.Fatalf("%d redeems of one code won, statuses = %v", wins, codes)
	}
	listed, err := db.ListAllowlist(d)
	if err != nil || len(listed) != 1 {
		t.Fatalf("allow-list = %v, %v, want just the winner", listed, err)
	}
}

func TestInviteShouldNotAdmitABannedCaller(t *testing.T) {
	x, d, _, owner := newAllowListXrpc(t)
	banned := syntax.DID("did:plc:banned")
	if err := d.PutBan(db.BanEntry{SubjectDid: banned}); err != nil {
		t.Fatal(err)
	}
	invite := mint(t, x, owner)

	if w := redeem(x, banned, invite.Code); w.Code != http.StatusForbidden {
		t.Fatalf("banned redeem = %d: %s", w.Code, w.Body.String())
	}
	if listed, _ := db.AllowlistContains(d, banned); listed {
		t.Fatal("a banned caller got on the allow-list")
	}
	// the refusal mustn't burn the code
	if w := redeem(x, "did:plc:stranger", invite.Code); w.Code != http.StatusOK {
		t.Fatalf("code after a banned attempt = %d: %s", w.Code, w.Body.String())
	}
}

func TestInviteShouldAcceptAnAlreadyAllowListedCaller(t *testing.T) {
	x, d, _, owner := newAllowListXrpc(t)
	squid := syntax.DID("did:plc:squid")
	if err := db.AddToAllowlist(d, squid); err != nil {
		t.Fatal(err)
	}
	invite := mint(t, x, owner)

	if w := redeem(x, squid, invite.Code); w.Code != http.StatusOK {
		t.Fatalf("redeem while listed = %d: %s", w.Code, w.Body.String())
	}
	if w := redeem(x, squid, invite.Code); w.Code != http.StatusBadRequest {
		t.Fatalf("the code survived a redeem, %d", w.Code)
	}
}

func TestInviteShouldBeMintedByAdminsOnly(t *testing.T) {
	x, d, _, _ := newAllowListXrpc(t)
	w := allowListCall(x, x.CreateInviteCode, "did:plc:stranger", http.MethodPost, org_tangled.TempServerCreateInviteCodeNSID, []byte(`{"useCount":1}`))
	if w.Code != http.StatusUnauthorized {
		t.Fatalf("stranger mint = %d: %s", w.Code, w.Body.String())
	}
	var n int
	if err := d.QueryRow(`select count(*) from invite_codes`).Scan(&n); err != nil || n != 0 {
		t.Fatalf("invite rows = %d, %v after a refused mint", n, err)
	}
}

func TestInviteShouldSurviveARestart(t *testing.T) {
	path := filepath.Join(t.TempDir(), "spindle.db")
	open := func() *db.DB {
		d, err := db.Make(t.Context(), path)
		if err != nil {
			t.Fatal(err)
		}
		return d
	}
	first := open()
	now := time.Unix(1_800_000_000, 0)
	if err := first.PutInvite("abc", "did:plc:admin", now, now.Add(inviteTTL)); err != nil {
		t.Fatal(err)
	}
	first.Close()

	second := open()
	defer second.Close()
	if err := second.RedeemInvite("abc", "did:plc:stranger", now.Add(time.Hour)); err != nil {
		t.Fatalf("redeem after reopening the db: %v", err)
	}
}
