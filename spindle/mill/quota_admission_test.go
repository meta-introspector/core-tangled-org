package mill

import (
	"context"
	"errors"
	"io"
	"log/slog"
	"path/filepath"
	"strings"
	"sync"
	"testing"
	"time"

	"tangled.org/core/notifier"
	"tangled.org/core/spindle/db"
	"tangled.org/core/spindle/models"
	"tangled.org/core/spindle/observability"
	"tangled.org/core/spindle/quota"

	millproto "tangled.org/core/spindle/mill/proto"
	millv1 "tangled.org/core/spindle/mill/proto/gen"
)

type scriptedStore struct {
	mu               sync.Mutex
	verdicts         []quota.Reservation
	reserved         []quota.ReserveRequest
	released         []string
	commits          []string
	seq              int
	releaseErr       error
	releaseFailCount int
	commitErr        error
	commitFailCount  int
}

func (s *scriptedStore) Reserve(_ context.Context, req quota.ReserveRequest) (quota.Reservation, error) {
	s.mu.Lock()
	defer s.mu.Unlock()
	s.reserved = append(s.reserved, req)
	var res quota.Reservation
	if s.seq < len(s.verdicts) {
		res = s.verdicts[s.seq]
	} else if len(s.verdicts) > 0 {
		res = s.verdicts[len(s.verdicts)-1]
	} else {
		res = quota.Reservation{ID: "res-1", Allowed: true, Reason: quota.ReasonUnlimited}
	}
	s.seq++
	return res, nil
}

func (s *scriptedStore) BeginCommit(context.Context, string) error { return nil }

func (s *scriptedStore) Commit(_ context.Context, id string) error {
	s.mu.Lock()
	defer s.mu.Unlock()
	s.commits = append(s.commits, id)
	if id == "res-cache-1" && s.commitFailCount > 0 {
		s.commitFailCount--
		return s.commitErr
	}
	return nil
}

func (s *scriptedStore) Release(_ context.Context, id string) error {
	s.mu.Lock()
	defer s.mu.Unlock()
	s.released = append(s.released, id)
	if id == "res-cache-1" && s.releaseFailCount > 0 {
		s.releaseFailCount--
		return s.releaseErr
	}
	return nil
}

func (s *scriptedStore) Recover(context.Context, []string) error { return nil }
func (s *scriptedStore) SetLimit(context.Context, string, string, int64) error {
	return nil
}
func (s *scriptedStore) GetLimit(context.Context, string, string) (*quota.Limit, error) {
	return nil, nil
}

func (s *scriptedStore) UnsetLimit(context.Context, string, string) error {
	return nil
}
func (s *scriptedStore) ListLimits(context.Context) ([]quota.Limit, error) { return nil, nil }
func (s *scriptedStore) ListUsage(context.Context) ([]quota.Usage, error)  { return nil, nil }
func (s *scriptedStore) MetricsSnapshot(context.Context) (quota.MetricsSnapshot, error) {
	return quota.MetricsSnapshot{}, nil
}

func (s *scriptedStore) snapshot() ([]quota.ReserveRequest, []string) {
	s.mu.Lock()
	defer s.mu.Unlock()
	return append([]quota.ReserveRequest(nil), s.reserved...), append([]string(nil), s.released...)
}

type quotaCandidate struct {
	sess     *millSession
	mu       sync.Mutex
	reserved int
	released int
}

func (c *quotaCandidate) counts() (int, int) {
	c.mu.Lock()
	defer c.mu.Unlock()
	return c.reserved, c.released
}

func addQuotaCandidate(t *testing.T, m *Mill, nodeID string, report func(attempt int) map[string]int64) *quotaCandidate {
	t.Helper()
	cand := &quotaCandidate{}
	var sess *millSession
	sess = addCandidateSession(t, m, nodeID, nil, 0, scriptedEncoder(func(msg *millproto.Message) error {
		if rs := msg.GetReserveSeat(); rs != nil {
			cand.mu.Lock()
			cand.reserved++
			attempt := cand.reserved
			cand.mu.Unlock()
			sess.deliver(rs.GetLeaseId(), &millproto.Message{ReserveResult: &millv1.ReserveResult{
				LeaseId:        rs.GetLeaseId(),
				Accepted:       true,
				QuotaResources: report(attempt),
			}})
			return nil
		}
		if msg.GetReleaseLease() != nil {
			cand.mu.Lock()
			cand.released++
			cand.mu.Unlock()
		}
		return nil
	}))
	cand.sess = sess
	return cand
}

func cacheReservationID(t *testing.T, lease *RemoteLease) string {
	t.Helper()
	lease.mu.Lock()
	defer lease.mu.Unlock()
	if len(lease.remoteQuotas) != 1 {
		t.Fatalf("remote reservation IDs = %v, want exactly one", lease.remoteQuotas)
	}
	for id := range lease.remoteQuotas {
		return id
	}
	return ""
}

func quotaMill(t *testing.T, store quota.Store) (*Mill, *db.DB) {
	t.Helper()
	bdb, err := db.Make(context.Background(), filepath.Join(t.TempDir(), "mill.db"))
	if err != nil {
		t.Fatalf("db.Make: %v", err)
	}
	t.Cleanup(func() { bdb.Close() })
	n := notifier.New()
	m := New(slog.New(slog.NewTextHandler(io.Discard, nil)), Config{
		BidTimeout:     time.Second,
		ReconnectGrace: time.Minute,
	})
	qm := quota.NewManager(store, 10*time.Millisecond, nil)
	t.Cleanup(qm.Close)
	m.Attach(bdb, &n, qm)
	return m, bdb
}

func fixedReport(vcpus, memoryMiB int64) func(int) map[string]int64 {
	return func(int) map[string]int64 {
		return map[string]int64{"workflows": 1, "vcpus": vcpus, "memory_mib": memoryMiB}
	}
}

func TestPlaceChargesReportedResourcesToPipelineIdentity(t *testing.T) {
	store := &scriptedStore{}
	m, _ := quotaMill(t, store)
	addQuotaCandidate(t, m, "node-a", fixedReport(2, 2048))

	wid := models.WorkflowId{PipelineId: models.PipelineId{Knot: "knot.test", Rkey: "rkey1"}, Name: "build"}
	slot, err := m.place(context.Background(), "dummy", wid, testWorkflow("build"))
	if err != nil {
		t.Fatalf("place: %v", err)
	}
	defer slot.Release()

	reserved, _ := store.snapshot()
	if len(reserved) != 1 {
		t.Fatalf("store saw %d reservations, want 1", len(reserved))
	}
	req := reserved[0]
	if req.Kind != quota.KindWorkflow {
		t.Errorf("kind = %q, want workflow", req.Kind)
	}
	// charge the pipeline identity, not executor input
	if req.Identity.OwnerDID != "did:plc:testowner" || req.Identity.RepoDID != "did:plc:testrepo" {
		t.Errorf("identity = %+v, want the pipeline's owner and repo", req.Identity)
	}
	want := quota.Resources{
		quota.ResourceWorkflows: 1,
		quota.ResourceVCPUs:     2,
		quota.ResourceMemoryMiB: 2048,
	}
	if len(req.Resources) != len(want) {
		t.Fatalf("resources = %v, want %v", req.Resources, want)
	}
	for res, amount := range want {
		if req.Resources[res] != amount {
			t.Errorf("resources[%s] = %d, want %d", res, req.Resources[res], amount)
		}
	}
}

func TestPlaceReleasesSeatBeforeWaitingOnQuota(t *testing.T) {
	store := &scriptedStore{verdicts: []quota.Reservation{
		{Allowed: false, Temporary: true, Reason: quota.ReasonRepoLimit, Resource: "vcpus"},
		{ID: "res-queued", Allowed: true, Reason: quota.ReasonWithinLimit},
	}}
	m, _ := quotaMill(t, store)
	cand := addQuotaCandidate(t, m, "node-a", fixedReport(2, 2048))

	wid := models.WorkflowId{PipelineId: models.PipelineId{Knot: "knot.test", Rkey: "rkey1"}, Name: "build"}
	slot, err := m.place(context.Background(), "dummy", wid, testWorkflow("build"))
	if err != nil {
		t.Fatalf("place: %v", err)
	}
	defer slot.Release()

	reserved, released := cand.counts()
	if reserved != 2 {
		t.Errorf("executor was asked %d times, want 2 (deferred bid then re-bid)", reserved)
	}
	if released != 1 {
		t.Errorf("executor seat releases = %d, want exactly 1 while quota waited", released)
	}

	m.mu.Lock()
	liveLeases := len(m.leases)
	liveReservations := len(m.reservations)
	m.mu.Unlock()
	if liveLeases != 1 || liveReservations != 0 {
		t.Errorf("leases=%d reservations=%d, want one published lease and no dangling seat", liveLeases, liveReservations)
	}

	if _, storeReleased := store.snapshot(); len(storeReleased) != 0 {
		t.Errorf("quota releases during a successful placement = %v, want none", storeReleased)
	}
}

func TestPlaceFailsAndReleasesSeatOnPermanentDenial(t *testing.T) {
	store := &scriptedStore{verdicts: []quota.Reservation{
		{Allowed: false, Temporary: false, Reason: "request_exceeds_limit", Resource: "memory_mib"},
	}}
	m, _ := quotaMill(t, store)
	metrics := observability.NewMetrics()
	m.RegisterMetrics(metrics)
	cand := addQuotaCandidate(t, m, "node-a", fixedReport(2, 2048))

	wid := models.WorkflowId{PipelineId: models.PipelineId{Knot: "knot.test", Rkey: "rkey1"}, Name: "build"}
	ctx, cancel := context.WithTimeout(context.Background(), 2*time.Second)
	defer cancel()
	slot, err := m.place(ctx, "dummy", wid, testWorkflow("build"))
	if err == nil {
		slot.Release()
		t.Fatal("place succeeded despite a permanent quota denial")
	}
	if !strings.Contains(err.Error(), "request_exceeds_limit") {
		t.Errorf("place error = %v, want the denial reason", err)
	}
	if _, released := cand.counts(); released != 1 {
		t.Errorf("executor seat releases = %d, want 1", released)
	}
	m.mu.Lock()
	live := len(m.leases) + len(m.reservations)
	m.mu.Unlock()
	if live != 0 {
		t.Errorf("mill kept %d lease records after a permanent denial", live)
	}
	families, err := metrics.Registry().Gather()
	if err != nil {
		t.Fatal(err)
	}
	var rejectedResult, admissionTotal float64
	for _, family := range families {
		for _, metric := range family.GetMetric() {
			labels := map[string]string{}
			for _, label := range metric.GetLabel() {
				labels[label.GetName()] = label.GetValue()
			}
			switch family.GetName() {
			case "spindle_mill_placement_results_total":
				if labels["result"] == "rejected" {
					rejectedResult += metric.GetCounter().GetValue()
				}
			case "spindle_mill_placement_admission_total":
				admissionTotal += metric.GetCounter().GetValue()
			}
		}
	}
	if rejectedResult != 1 || admissionTotal != 1 {
		t.Fatalf("quota denial metrics = rejected result %v admission decisions %v, want one of each", rejectedResult, admissionTotal)
	}
}

func TestPlaceRejectsRebidWithDifferentResources(t *testing.T) {
	store := &scriptedStore{verdicts: []quota.Reservation{
		{Allowed: false, Temporary: true, Reason: quota.ReasonRepoLimit, Resource: "vcpus"},
		{ID: "res-queued", Allowed: true, Reason: quota.ReasonWithinLimit},
		{ID: "res-second", Allowed: true, Reason: quota.ReasonWithinLimit},
	}}
	m, _ := quotaMill(t, store)
	cand := addQuotaCandidate(t, m, "node-a", func(attempt int) map[string]int64 {
		if attempt >= 2 {
			return map[string]int64{"workflows": 1, "vcpus": 8, "memory_mib": 2048}
		}
		return map[string]int64{"workflows": 1, "vcpus": 2, "memory_mib": 2048}
	})

	wid := models.WorkflowId{PipelineId: models.PipelineId{Knot: "knot.test", Rkey: "rkey1"}, Name: "build"}
	ctx, cancel := context.WithTimeout(context.Background(), 3*time.Second)
	defer cancel()
	slot, err := m.place(ctx, "dummy", wid, testWorkflow("build"))
	if err != nil {
		t.Fatalf("place: %v", err)
	}
	defer slot.Release()

	_, released := store.snapshot()
	if len(released) == 0 {
		t.Fatal("mismatched re-bid kept its quota reservation")
	}
	if released[0] != "res-queued" {
		t.Errorf("released %v, want the mismatched reservation res-queued first", released)
	}
	if _, seatReleases := cand.counts(); seatReleases < 2 {
		t.Errorf("executor seat releases = %d, want at least 2 (deferred bid and mismatched re-bid)", seatReleases)
	}
}

func TestSlotReleaseReleasesQuotaExactlyOnce(t *testing.T) {
	store := &scriptedStore{verdicts: []quota.Reservation{
		{ID: "res-1", Allowed: true, Reason: quota.ReasonWithinLimit},
	}}
	m, _ := quotaMill(t, store)
	addQuotaCandidate(t, m, "node-a", fixedReport(2, 2048))

	wid := models.WorkflowId{PipelineId: models.PipelineId{Knot: "knot.test", Rkey: "rkey1"}, Name: "build"}
	slot, err := m.place(context.Background(), "dummy", wid, testWorkflow("build"))
	if err != nil {
		t.Fatalf("place: %v", err)
	}

	// teardown must release once
	slot.Release()
	slot.Release()
	_, released := store.snapshot()
	if len(released) != 1 || released[0] != "res-1" {
		t.Fatalf("quota releases = %v, want exactly [res-1]", released)
	}
}

func TestFailedLeaseAfterDisconnectReleasesQuotaOnce(t *testing.T) {
	store := &scriptedStore{verdicts: []quota.Reservation{
		{ID: "res-1", Allowed: true, Reason: quota.ReasonWithinLimit},
	}}
	m, _ := quotaMill(t, store)
	cand := addQuotaCandidate(t, m, "node-a", fixedReport(2, 2048))

	wid := models.WorkflowId{PipelineId: models.PipelineId{Knot: "knot.test", Rkey: "rkey1"}, Name: "build"}
	slot, err := m.place(context.Background(), "dummy", wid, testWorkflow("build"))
	if err != nil {
		t.Fatalf("place: %v", err)
	}

	m.mu.Lock()
	var lease *RemoteLease
	for _, l := range m.leases {
		lease = l
	}
	m.mu.Unlock()
	if lease == nil {
		t.Fatal("no published lease")
	}

	m.detachSession(cand.sess)
	m.failLeasesAfterGrace(cand.sess)

	_, released := store.snapshot()
	if len(released) != 1 {
		t.Fatalf("quota releases after executor loss = %v, want exactly one", released)
	}
	slot.Release()
	if _, after := store.snapshot(); len(after) != 1 {
		t.Fatalf("quota releases after slot unwind = %v, want still exactly one", after)
	}
}

func TestCacheReserveChargesTheLeaseSubject(t *testing.T) {
	store := &scriptedStore{verdicts: []quota.Reservation{
		{ID: "res-workflow", Allowed: true, Reason: quota.ReasonWithinLimit},
		{ID: "res-cache", Allowed: true, Reason: quota.ReasonWithinLimit},
	}}
	m, _ := quotaMill(t, store)
	cand := addQuotaCandidate(t, m, "node-a", fixedReport(2, 2048))

	wid := models.WorkflowId{PipelineId: models.PipelineId{Knot: "knot.test", Rkey: "rkey1"}, Name: "build"}
	slot, err := m.place(context.Background(), "dummy", wid, testWorkflow("build"))
	if err != nil {
		t.Fatalf("place: %v", err)
	}
	defer slot.Release()

	m.mu.Lock()
	var leaseID string
	for id := range m.leases {
		leaseID = id
	}
	m.mu.Unlock()

	m.handleQuotaRequest(cand.sess, &millv1.QuotaRequest{
		RequestId: "req-1",
		Operation: millv1.QuotaOperation_QUOTA_OPERATION_RESERVE,
		Kind:      string(quota.KindNixCache),
		Key:       "narhash",
		LeaseId:   leaseID,
		Resources: map[string]int64{"cache_storage_bytes": 4096},
	})

	reserved, _ := store.snapshot()
	if len(reserved) != 2 {
		t.Fatalf("store saw %d reservations, want workflow then cache", len(reserved))
	}
	cache := reserved[1]
	if cache.Kind != quota.KindNixCache || cache.Key != "narhash" {
		t.Errorf("cache reservation = %+v, want a nix_cache charge for narhash", cache)
	}
	if cache.Identity.OwnerDID != "did:plc:testowner" || cache.Identity.RepoDID != "did:plc:testrepo" {
		t.Errorf("cache identity = %+v, want the lease's subject", cache.Identity)
	}
	if cache.Resources[quota.ResourceCacheStorageBytes] != 4096 {
		t.Errorf("cache resources = %v, want 4096 cache bytes", cache.Resources)
	}
}

func TestCacheReserveRejectsUnknownLeaseAndWorkflowKind(t *testing.T) {
	store := &scriptedStore{}
	m, _ := quotaMill(t, store)
	cand := addQuotaCandidate(t, m, "node-a", fixedReport(2, 2048))

	var replies []*millv1.QuotaResponse
	sess := cand.sess
	sess.enc = scriptedEncoder(func(msg *millproto.Message) error {
		if resp := msg.GetQuotaResp(); resp != nil {
			replies = append(replies, resp)
		}
		return nil
	})

	m.handleQuotaRequest(sess, &millv1.QuotaRequest{
		RequestId: "req-1",
		Operation: millv1.QuotaOperation_QUOTA_OPERATION_RESERVE,
		Kind:      string(quota.KindNixCache),
		Key:       "narhash",
		LeaseId:   "nope",
		Resources: map[string]int64{"cache_storage_bytes": 10},
	})
	m.handleQuotaRequest(sess, &millv1.QuotaRequest{
		RequestId: "req-2",
		Operation: millv1.QuotaOperation_QUOTA_OPERATION_RESERVE,
		Kind:      string(quota.KindWorkflow),
		Key:       "narhash",
		LeaseId:   "nope",
		Resources: map[string]int64{"cache_storage_bytes": 10},
	})
	m.handleQuotaRequest(sess, &millv1.QuotaRequest{
		RequestId: "req-3",
		Operation: millv1.QuotaOperation_QUOTA_OPERATION_RESERVE,
		Kind:      string(quota.KindNixCache),
		Key:       "narhash",
		LeaseId:   "nope",
		Resources: map[string]int64{"gpu_slices": 1},
	})

	if len(replies) != 3 {
		t.Fatalf("got %d replies, want 3", len(replies))
	}
	for i, resp := range replies {
		if resp.GetAllowed() || resp.GetError() == "" {
			t.Errorf("reply %d = %+v, want a refusal with an error", i, resp)
		}
	}
	if !strings.Contains(replies[2].GetError(), "cache_storage_bytes") {
		t.Fatalf("non-cache resource rejection = %q", replies[2].GetError())
	}
	if reserved, _ := store.snapshot(); len(reserved) != 0 {
		t.Errorf("store was asked to reserve %v, want nothing", reserved)
	}
}

func TestCacheReserveReplayRequiresSameResources(t *testing.T) {
	store := &scriptedStore{verdicts: []quota.Reservation{
		{ID: "res-workflow", Allowed: true, Reason: quota.ReasonWithinLimit},
		{ID: "res-cache", Allowed: true, Reason: quota.ReasonWithinLimit},
	}}
	m, _ := quotaMill(t, store)
	cand := addQuotaCandidate(t, m, "node-a", fixedReport(2, 2048))

	wid := models.WorkflowId{PipelineId: models.PipelineId{Knot: "knot.test", Rkey: "rkey1"}, Name: "build"}
	slot, err := m.place(context.Background(), "dummy", wid, testWorkflow("build"))
	if err != nil {
		t.Fatalf("place: %v", err)
	}
	defer slot.Release()

	m.mu.Lock()
	var leaseID string
	for id := range m.leases {
		leaseID = id
	}
	m.mu.Unlock()

	reserve := func(requestID string, bytes int64) (quota.Reservation, error) {
		return m.reserveRemoteQuota(cand.sess, &millv1.QuotaRequest{
			RequestId: requestID,
			Operation: millv1.QuotaOperation_QUOTA_OPERATION_RESERVE,
			Kind:      string(quota.KindNixCache),
			Key:       "narhash",
			LeaseId:   leaseID,
			Resources: map[string]int64{"cache_storage_bytes": bytes},
		})
	}

	first, err := reserve("req-1", 4096)
	if err != nil || !first.Allowed {
		t.Fatalf("first reserve = %+v, %v", first, err)
	}

	// an executor retry with the same charge replays idempotently
	retry, err := reserve("req-2", 4096)
	if err != nil || !retry.Allowed || retry.ID != first.ID {
		t.Fatalf("idempotent retry = %+v, %v, want reservation %q", retry, err, first.ID)
	}

	// but a repeat with an inflated charge must not ride the existing reservation
	if inflated, err := reserve("req-3", 1<<40); err == nil || inflated.Allowed {
		t.Fatalf("inflated replay = %+v, %v, want a refusal", inflated, err)
	}

	if reserved, _ := store.snapshot(); len(reserved) != 2 {
		t.Fatalf("store saw %d reservations, want workflow then one cache charge", len(reserved))
	}
}

func TestCacheReserveDuplicateQueuesUntilFirstSettles(t *testing.T) {
	// identical charges dedup to one reservation row, so the manager makes a
	// concurrent second reserve wait instead of handing out the same id; the
	// executor re-polls and lands once the first workflow settles
	store := &scriptedStore{verdicts: []quota.Reservation{
		{ID: "res-wf-a", Allowed: true, Reason: quota.ReasonWithinLimit},
		{ID: "res-wf-b", Allowed: true, Reason: quota.ReasonWithinLimit},
		{ID: "res-cache", Allowed: true, Reason: quota.ReasonWithinLimit},
		// the deduped row is still active, so the second reserve sees the
		// same id and the manager turns it into a queued verdict
		{ID: "res-cache", Allowed: true, Reason: quota.ReasonWithinLimit},
		// after the first commit the content is allocated, so a retry is
		// allowed without a fresh reservation
		{Allowed: true, Reason: quota.ReasonWithinLimit},
	}}
	m, _ := quotaMill(t, store)
	candA := addQuotaCandidate(t, m, "node-a", fixedReport(2, 2048))
	candB := addQuotaCandidate(t, m, "node-b", fixedReport(2, 2048))

	sessFor := func(l *RemoteLease) *millSession {
		if l.nodeID == "node-a" {
			return candA.sess
		}
		return candB.sess
	}
	placeLease := func(name string) *RemoteLease {
		wid := models.WorkflowId{PipelineId: models.PipelineId{Knot: "knot.test", Rkey: "rkey1"}, Name: name}
		slot, err := m.place(context.Background(), "dummy", wid, testWorkflow(name))
		if err != nil {
			t.Fatalf("place %s: %v", name, err)
		}
		t.Cleanup(slot.Release)
		return slot.(*millSlot).lease
	}
	leaseA := placeLease("build-a")
	leaseB := placeLease("build-b")

	reserve := func(l *RemoteLease, reqID string) (quota.Reservation, error) {
		return m.reserveRemoteQuota(sessFor(l), &millv1.QuotaRequest{
			RequestId: reqID,
			Operation: millv1.QuotaOperation_QUOTA_OPERATION_RESERVE,
			Kind:      string(quota.KindNixCache),
			Key:       "narhash",
			LeaseId:   l.id,
			Resources: map[string]int64{"cache_storage_bytes": 4096},
		})
	}

	first, err := reserve(leaseA, "req-a")
	if err != nil || !first.Allowed || first.ID == "" {
		t.Fatalf("first reserve = %+v, %v", first, err)
	}

	dup, err := reserve(leaseB, "req-b")
	if err != nil {
		t.Fatalf("duplicate reserve errored instead of waiting: %v", err)
	}
	if dup.Allowed || !dup.Temporary {
		t.Fatalf("duplicate reserve = %+v, want a temporary queued verdict", dup)
	}

	if err := m.transitionRemoteQuota(sessFor(leaseA), &millv1.QuotaRequest{
		RequestId:     "commit-a",
		Operation:     millv1.QuotaOperation_QUOTA_OPERATION_COMMIT,
		LeaseId:       leaseA.id,
		ReservationId: first.ID,
	}); err != nil {
		t.Fatalf("commit: %v", err)
	}

	retry, err := reserve(leaseB, "req-b2")
	if err != nil || !retry.Allowed {
		t.Fatalf("retry after settle = %+v, %v", retry, err)
	}
	if retry.ID == first.ID {
		t.Fatalf("retry reused settled reservation %q", retry.ID)
	}

	m.quotaLifecycleMu.Lock()
	_, tracked := m.quotaLeases[first.ID]
	m.quotaLifecycleMu.Unlock()
	if tracked {
		t.Fatal("settled reservation is still tracked")
	}
}

func TestBidRejectsOutOfRangeReportedResources(t *testing.T) {
	store := &scriptedStore{}
	m, _ := quotaMill(t, store)
	// two workflows for one seat is impossible, so the bid must die rather
	// than become a quota charge
	cand := addQuotaCandidate(t, m, "node-a", func(int) map[string]int64 {
		return map[string]int64{"workflows": -1, "vcpus": 2}
	})

	wid := models.WorkflowId{PipelineId: models.PipelineId{Knot: "knot.test", Rkey: "rkey1"}, Name: "build"}
	ctx, cancel := context.WithTimeout(context.Background(), 300*time.Millisecond)
	defer cancel()
	slot, err := m.place(ctx, "dummy", wid, testWorkflow("build"))
	if err == nil {
		slot.Release()
		t.Fatal("place accepted a bid claiming two workflows for one seat")
	}
	if !errors.Is(err, context.DeadlineExceeded) {
		t.Errorf("place error = %v, want the placement to keep waiting for a sane bid", err)
	}
	if reserved, _ := store.snapshot(); len(reserved) != 0 {
		t.Errorf("store was asked to charge %v, want nothing", reserved)
	}
	if _, released := cand.counts(); released == 0 {
		t.Error("the invalid bid's seat was never released")
	}
}

func TestLiveQuotaReservationIDsSurviveRestart(t *testing.T) {
	store := &scriptedStore{verdicts: []quota.Reservation{
		{ID: "res-workflow", Allowed: true, Reason: quota.ReasonWithinLimit},
	}}
	m, bdb := quotaMill(t, store)
	addQuotaCandidate(t, m, "node-a", fixedReport(2, 2048))

	wid := models.WorkflowId{PipelineId: models.PipelineId{Knot: "knot.test", Rkey: "rkey1"}, Name: "build"}
	if _, err := m.place(context.Background(), "dummy", wid, testWorkflow("build")); err != nil {
		t.Fatalf("place: %v", err)
	}

	if ids := m.LiveQuotaReservationIDs(); len(ids) != 1 || quota.StorageReservationID(ids[0]) != "res-workflow" {
		t.Fatalf("live ids = %v, want one fenced ID for res-workflow", ids)
	}

	// a fresh mill over the same db is the restart. the charge is only
	// recoverable because the lease row carries its id
	n := notifier.New()
	restarted := New(slog.New(slog.NewTextHandler(io.Discard, nil)), Config{ReconnectGrace: time.Minute})
	qm := quota.NewManager(store, 10*time.Millisecond, nil)
	t.Cleanup(qm.Close)
	restarted.Attach(bdb, &n, qm)
	if err := restarted.RestoreState(); err != nil {
		t.Fatalf("RestoreState: %v", err)
	}

	ids := restarted.LiveQuotaReservationIDs()
	if len(ids) != 1 || quota.StorageReservationID(ids[0]) != "res-workflow" {
		t.Fatalf("restored live ids = %v, want one fenced ID for res-workflow", ids)
	}

	restarted.mu.Lock()
	var lease *RemoteLease
	for _, l := range restarted.leases {
		lease = l
	}
	restarted.mu.Unlock()
	if lease.ownerDID != "did:plc:testowner" || lease.repoDID != "did:plc:testrepo" {
		t.Errorf("restored subject = %q/%q, want the persisted owner and repo", lease.ownerDID, lease.repoDID)
	}

	// the restored lease is an orphan nobody reclaims, and failing it hands
	// the charge back exactly once
	reason := "executor did not reconnect after mill restart"
	if err := restarted.finishOrphan(lease, string(models.StatusKindFailed), &reason, nil); err != nil {
		t.Fatalf("finishOrphan: %v", err)
	}
	if _, released := store.snapshot(); len(released) != 1 || released[0] != "res-workflow" {
		t.Fatalf("releases after orphan sweep = %v, want exactly [res-workflow]", released)
	}
}

func TestPersistedLeaseCarriesQuotaReservation(t *testing.T) {
	store := &scriptedStore{verdicts: []quota.Reservation{
		{ID: "res-workflow", Allowed: true, Reason: quota.ReasonWithinLimit},
	}}
	m, bdb := quotaMill(t, store)
	addQuotaCandidate(t, m, "node-a", fixedReport(2, 2048))

	wid := models.WorkflowId{PipelineId: models.PipelineId{Knot: "knot.test", Rkey: "rkey1"}, Name: "build"}
	slot, err := m.place(context.Background(), "dummy", wid, testWorkflow("build"))
	if err != nil {
		t.Fatalf("place: %v", err)
	}
	defer slot.Release()

	rows, err := bdb.ListMillLeases()
	if err != nil {
		t.Fatalf("ListMillLeases: %v", err)
	}
	if len(rows) != 1 {
		t.Fatalf("persisted %d leases, want 1", len(rows))
	}
	if quota.StorageReservationID(rows[0].QuotaReservationID) != "res-workflow" {
		t.Errorf("persisted reservation id = %q, want a fenced ID for res-workflow", rows[0].QuotaReservationID)
	}
	if rows[0].OwnerDID != "did:plc:testowner" || rows[0].RepoDID != "did:plc:testrepo" {
		t.Errorf("persisted subject = %q/%q, want the pipeline's owner and repo", rows[0].OwnerDID, rows[0].RepoDID)
	}
}

func TestUnchargeablePlacementStillRuns(t *testing.T) {
	store := &scriptedStore{}
	m, _ := quotaMill(t, store)
	// an engine with no quota reporter charges nothing, the fleet must still
	// place its work
	addQuotaCandidate(t, m, "node-a", func(int) map[string]int64 { return nil })

	wid := models.WorkflowId{PipelineId: models.PipelineId{Knot: "knot.test", Rkey: "rkey1"}, Name: "build"}
	slot, err := m.place(context.Background(), "dummy", wid, testWorkflow("build"))
	if err != nil {
		t.Fatalf("place: %v", err)
	}
	defer slot.Release()

	if reserved, _ := store.snapshot(); len(reserved) != 0 {
		t.Errorf("store was asked to charge %v, want nothing", reserved)
	}
	if ids := m.LiveQuotaReservationIDs(); len(ids) != 0 {
		t.Errorf("live ids = %v, want none", ids)
	}
}

func TestCacheReservationDuplicateIDRace(t *testing.T) {
	store := &scriptedStore{
		verdicts: []quota.Reservation{
			{ID: "res-workflow", Allowed: true, Reason: quota.ReasonWithinLimit},
			{ID: "res-cache-1", Allowed: true, Reason: quota.ReasonWithinLimit},
			{ID: "res-cache-1", Allowed: true, Reason: quota.ReasonWithinLimit},
		},
	}
	m, _ := quotaMill(t, store)
	cand := addQuotaCandidate(t, m, "node-a", fixedReport(2, 2048))

	wid := models.WorkflowId{PipelineId: models.PipelineId{Knot: "knot.test", Rkey: "rkey1"}, Name: "build"}
	slot, err := m.place(context.Background(), "dummy", wid, testWorkflow("build"))
	if err != nil {
		t.Fatalf("place: %v", err)
	}

	m.mu.Lock()
	var leaseID string
	for id := range m.leases {
		leaseID = id
	}
	lease := m.leases[leaseID]
	m.mu.Unlock()

	var replies []*millproto.Message
	cand.sess.enc = scriptedEncoder(func(msg *millproto.Message) error {
		replies = append(replies, msg)
		return nil
	})

	m.handleQuotaRequest(cand.sess, &millv1.QuotaRequest{
		RequestId: "req-1",
		Operation: millv1.QuotaOperation_QUOTA_OPERATION_RESERVE,
		Kind:      string(quota.KindNixCache),
		Key:       "narhash",
		LeaseId:   leaseID,
		Resources: map[string]int64{"cache_storage_bytes": 4096},
	})
	reservationID := cacheReservationID(t, lease)

	m.handleQuotaRequest(cand.sess, &millv1.QuotaRequest{
		RequestId:     "req-2",
		Operation:     millv1.QuotaOperation_QUOTA_OPERATION_BEGIN_COMMIT,
		ReservationId: reservationID,
		LeaseId:       leaseID,
	})

	m.handleQuotaRequest(cand.sess, &millv1.QuotaRequest{
		RequestId: "req-3",
		Operation: millv1.QuotaOperation_QUOTA_OPERATION_RESERVE,
		Kind:      string(quota.KindNixCache),
		Key:       "narhash",
		LeaseId:   leaseID,
		Resources: map[string]int64{"cache_storage_bytes": 4096},
	})

	lease.mu.Lock()
	rq, ok := lease.remoteQuotas[reservationID]
	lease.mu.Unlock()

	if !ok {
		t.Errorf("reservation %q was not found in remoteQuotas", reservationID)
	}
	if !rq.committing {
		t.Errorf("publishing ID was not tracked as committing in remoteQuotas")
	}

	slot.Release()

	_, released := store.snapshot()
	for _, rel := range released {
		if rel == "res-cache-1" {
			t.Errorf("publishing row was released during terminal cleanup")
		}
	}
}

func TestCacheReservationCommitAfterTeardown(t *testing.T) {
	store := &scriptedStore{
		verdicts: []quota.Reservation{
			{ID: "res-workflow", Allowed: true, Reason: quota.ReasonWithinLimit},
			{ID: "res-cache-1", Allowed: true, Reason: quota.ReasonWithinLimit},
		},
	}
	m, _ := quotaMill(t, store)
	cand := addQuotaCandidate(t, m, "node-a", fixedReport(2, 2048))

	wid := models.WorkflowId{PipelineId: models.PipelineId{Knot: "knot.test", Rkey: "rkey1"}, Name: "build"}
	slot, err := m.place(context.Background(), "dummy", wid, testWorkflow("build"))
	if err != nil {
		t.Fatalf("place: %v", err)
	}

	m.mu.Lock()
	var leaseID string
	for id := range m.leases {
		leaseID = id
	}
	lease := m.leases[leaseID]
	m.mu.Unlock()

	var replies []*millproto.Message
	cand.sess.enc = scriptedEncoder(func(msg *millproto.Message) error {
		replies = append(replies, msg)
		return nil
	})

	m.handleQuotaRequest(cand.sess, &millv1.QuotaRequest{
		RequestId: "req-1",
		Operation: millv1.QuotaOperation_QUOTA_OPERATION_RESERVE,
		Kind:      string(quota.KindNixCache),
		Key:       "narhash",
		LeaseId:   leaseID,
		Resources: map[string]int64{"cache_storage_bytes": 4096},
	})
	reservationID := cacheReservationID(t, lease)

	m.handleQuotaRequest(cand.sess, &millv1.QuotaRequest{
		RequestId:     "req-2",
		Operation:     millv1.QuotaOperation_QUOTA_OPERATION_BEGIN_COMMIT,
		ReservationId: reservationID,
		LeaseId:       leaseID,
	})

	slot.Release()

	m.mu.Lock()
	_, inLeases := m.leases[leaseID]
	m.mu.Unlock()

	if inLeases {
		t.Errorf("lease still in m.leases after teardown")
	}

	store.mu.Lock()
	committedBefore := len(store.commits) > 0 && store.commits[0] == "res-cache-1"
	store.mu.Unlock()

	if !committedBefore {
		t.Errorf("store did not receive teardown commit for res-cache-1")
	}

	m.handleQuotaRequest(cand.sess, &millv1.QuotaRequest{
		RequestId:     "req-3",
		Operation:     millv1.QuotaOperation_QUOTA_OPERATION_COMMIT,
		ReservationId: reservationID,
		LeaseId:       leaseID,
	})

	for _, reply := range replies {
		if resp := reply.GetQuotaResp(); resp != nil && resp.GetRequestId() == "req-3" {
			if resp.GetError() != "" {
				t.Errorf("commit failed after teardown: %s", resp.GetError())
			}
		}
	}

	m.quotaLifecycleMu.Lock()
	_, inQuotaLeasesAfter := m.quotaLeases[reservationID]
	m.quotaLifecycleMu.Unlock()

	if inQuotaLeasesAfter {
		t.Errorf("reservation was not dropped from m.quotaLeases after commit finished")
	}
}

func TestCacheReservationFailedReleaseRetry(t *testing.T) {
	store := &scriptedStore{
		verdicts: []quota.Reservation{
			{ID: "res-workflow", Allowed: true, Reason: quota.ReasonWithinLimit},
			{ID: "res-cache-1", Allowed: true, Reason: quota.ReasonWithinLimit},
		},
		releaseErr:       errors.New("db error"),
		releaseFailCount: 1,
	}
	m, _ := quotaMill(t, store)
	cand := addQuotaCandidate(t, m, "node-a", fixedReport(2, 2048))

	wid := models.WorkflowId{PipelineId: models.PipelineId{Knot: "knot.test", Rkey: "rkey1"}, Name: "build"}
	slot, err := m.place(context.Background(), "dummy", wid, testWorkflow("build"))
	if err != nil {
		t.Fatalf("place: %v", err)
	}
	defer slot.Release()

	m.mu.Lock()
	var leaseID string
	for id := range m.leases {
		leaseID = id
	}
	lease := m.leases[leaseID]
	m.mu.Unlock()

	m.handleQuotaRequest(cand.sess, &millv1.QuotaRequest{
		RequestId: "req-1",
		Operation: millv1.QuotaOperation_QUOTA_OPERATION_RESERVE,
		Kind:      string(quota.KindNixCache),
		Key:       "narhash",
		LeaseId:   leaseID,
		Resources: map[string]int64{"cache_storage_bytes": 4096},
	})
	reservationID := cacheReservationID(t, lease)

	err = m.cleanupLease(lease)
	if err == nil {
		t.Errorf("cleanupLease succeeded despite failed release")
	}

	lease.mu.Lock()
	_, retained := lease.remoteQuotas[reservationID]
	retryScheduled := lease.cleanupRetry
	lease.mu.Unlock()

	if !retained {
		t.Errorf("res-cache-1 was not retained in lease.remoteQuotas on failure")
	}
	if !retryScheduled {
		t.Errorf("retry was not scheduled on failure")
	}

	err = m.cleanupLease(lease)
	if err != nil {
		t.Errorf("cleanupLease failed on retry: %v", err)
	}

	lease.mu.Lock()
	_, retainedAfter := lease.remoteQuotas[reservationID]
	lease.mu.Unlock()

	if retainedAfter {
		t.Errorf("res-cache-1 was not removed from lease.remoteQuotas after successful retry")
	}
}

func TestCacheReservationStaleEpochRejected(t *testing.T) {
	store := &scriptedStore{
		verdicts: []quota.Reservation{
			{ID: "res-workflow", Allowed: true, Reason: quota.ReasonWithinLimit},
			{ID: "res-cache-1", Allowed: true, Reason: quota.ReasonWithinLimit},
		},
	}
	m, _ := quotaMill(t, store)
	cand := addQuotaCandidate(t, m, "node-a", fixedReport(2, 2048))

	wid := models.WorkflowId{PipelineId: models.PipelineId{Knot: "knot.test", Rkey: "rkey1"}, Name: "build"}
	slot, err := m.place(context.Background(), "dummy", wid, testWorkflow("build"))
	if err != nil {
		t.Fatalf("place: %v", err)
	}
	defer slot.Release()

	m.mu.Lock()
	var leaseID string
	for id := range m.leases {
		leaseID = id
	}
	lease := m.leases[leaseID]
	m.mu.Unlock()

	var replies []*millproto.Message
	cand.sess.enc = scriptedEncoder(func(msg *millproto.Message) error {
		replies = append(replies, msg)
		return nil
	})

	m.handleQuotaRequest(cand.sess, &millv1.QuotaRequest{
		RequestId: "req-1",
		Operation: millv1.QuotaOperation_QUOTA_OPERATION_RESERVE,
		Kind:      string(quota.KindNixCache),
		Key:       "narhash",
		LeaseId:   leaseID,
		Resources: map[string]int64{"cache_storage_bytes": 4096},
	})
	reservationID := cacheReservationID(t, lease)

	staleSess := newSession(cand.sess.nodeID, "stale-epoch-999", cand.sess.labels, cand.sess.enc, cand.sess.l)

	m.handleQuotaRequest(cand.sess, &millv1.QuotaRequest{
		RequestId:     "req-wrong-lease",
		Operation:     millv1.QuotaOperation_QUOTA_OPERATION_BEGIN_COMMIT,
		ReservationId: reservationID,
		LeaseId:       "another-workflow",
	})

	m.handleQuotaRequest(staleSess, &millv1.QuotaRequest{
		RequestId:     "req-2",
		Operation:     millv1.QuotaOperation_QUOTA_OPERATION_BEGIN_COMMIT,
		ReservationId: reservationID,
		LeaseId:       leaseID,
	})

	var foundError, foundOwnerError bool
	for _, reply := range replies {
		if resp := reply.GetQuotaResp(); resp != nil {
			if strings.Contains(resp.GetError(), "stale epoch") {
				foundError = true
			}
			if strings.Contains(resp.GetError(), "another workflow") {
				foundOwnerError = true
			}
		}
	}
	if !foundError {
		t.Errorf("stale epoch BeginCommit was not rejected with 'stale epoch' error")
	}
	if !foundOwnerError {
		t.Errorf("wrong-lease BeginCommit was not rejected with ownership error")
	}
}
func TestCacheReservationTeardownCommitRetry(t *testing.T) {
	store := &scriptedStore{
		verdicts: []quota.Reservation{
			{ID: "res-workflow", Allowed: true, Reason: quota.ReasonWithinLimit},
			{ID: "res-cache-1", Allowed: true, Reason: quota.ReasonWithinLimit},
		},
		commitErr:       errors.New("db error"),
		commitFailCount: 1,
	}
	m, _ := quotaMill(t, store)
	cand := addQuotaCandidate(t, m, "node-a", fixedReport(2, 2048))

	wid := models.WorkflowId{PipelineId: models.PipelineId{Knot: "knot.test", Rkey: "rkey1"}, Name: "build"}
	slot, err := m.place(context.Background(), "dummy", wid, testWorkflow("build"))
	if err != nil {
		t.Fatalf("place: %v", err)
	}

	m.mu.Lock()
	var leaseID string
	for id := range m.leases {
		leaseID = id
	}
	lease := m.leases[leaseID]
	m.mu.Unlock()

	m.handleQuotaRequest(cand.sess, &millv1.QuotaRequest{
		RequestId: "req-1",
		Operation: millv1.QuotaOperation_QUOTA_OPERATION_RESERVE,
		Kind:      string(quota.KindNixCache),
		Key:       "narhash",
		LeaseId:   leaseID,
		Resources: map[string]int64{"cache_storage_bytes": 4096},
	})
	reservationID := cacheReservationID(t, lease)

	m.handleQuotaRequest(cand.sess, &millv1.QuotaRequest{
		RequestId:     "req-2",
		Operation:     millv1.QuotaOperation_QUOTA_OPERATION_BEGIN_COMMIT,
		ReservationId: reservationID,
		LeaseId:       leaseID,
	})

	slot.Release()

	lease.mu.Lock()
	rq, retained := lease.remoteQuotas[reservationID]
	lease.mu.Unlock()

	if !retained || !rq.committing {
		t.Errorf("res-cache-1 was not retained as committing in lease.remoteQuotas on commit failure")
	}

	m.quotaLifecycleMu.Lock()
	_, inQuotaLeases := m.quotaLeases[reservationID]
	m.quotaLifecycleMu.Unlock()
	if !inQuotaLeases {
		t.Errorf("reservation was not kept in m.quotaLeases on commit failure")
	}

	store.mu.Lock()
	store.commitFailCount = 0
	store.mu.Unlock()

	err = m.cleanupLease(lease)
	if err != nil {
		t.Errorf("cleanupLease failed on retry: %v", err)
	}

	lease.mu.Lock()
	_, retainedAfter := lease.remoteQuotas[reservationID]
	lease.mu.Unlock()

	if retainedAfter {
		t.Errorf("res-cache-1 was not removed from lease.remoteQuotas after successful retry")
	}

	m.quotaLifecycleMu.Lock()
	_, inQuotaLeasesAfter := m.quotaLeases[reservationID]
	m.quotaLifecycleMu.Unlock()
	if inQuotaLeasesAfter {
		t.Errorf("reservation was not removed from m.quotaLeases after successful retry")
	}
}

func TestBlockedSendDoesNotFreezeMill(t *testing.T) {
	store := &scriptedStore{
		verdicts: []quota.Reservation{
			{ID: "res-workflow-A", Allowed: true, Reason: quota.ReasonWithinLimit},
			{ID: "res-cache-A", Allowed: true, Reason: quota.ReasonWithinLimit},
			{ID: "res-workflow-B", Allowed: true, Reason: quota.ReasonWithinLimit},
			{ID: "res-cache-B", Allowed: true, Reason: quota.ReasonWithinLimit},
		},
	}
	m, _ := quotaMill(t, store)

	candA := addQuotaCandidate(t, m, "node-a", fixedReport(2, 2048))
	widA := models.WorkflowId{PipelineId: models.PipelineId{Knot: "knot.test", Rkey: "rkeyA"}, Name: "buildA"}
	slotA, err := m.place(context.Background(), "dummy", widA, testWorkflow("buildA"))
	if err != nil {
		t.Fatalf("place A: %v", err)
	}
	defer slotA.Release()

	m.mu.Lock()
	var leaseIDA string
	for id, lease := range m.leases {
		if lease.nodeID == "node-a" {
			leaseIDA = id
			break
		}
	}
	m.mu.Unlock()

	candB := addQuotaCandidate(t, m, "node-b", fixedReport(2, 2048))
	widB := models.WorkflowId{PipelineId: models.PipelineId{Knot: "knot.test", Rkey: "rkeyB"}, Name: "buildB"}
	slotB, err := m.place(context.Background(), "dummy", widB, testWorkflow("buildB"))
	if err != nil {
		t.Fatalf("place B: %v", err)
	}
	defer slotB.Release()

	m.mu.Lock()
	var leaseIDB string
	for id, lease := range m.leases {
		if lease.nodeID == "node-b" {
			leaseIDB = id
			break
		}
	}
	m.mu.Unlock()

	// hold one response write open while an unrelated session completes
	blockedCh := make(chan struct{})
	sendStarted := make(chan struct{})
	var blockOnce sync.Once
	candA.sess.enc = scriptedEncoder(func(msg *millproto.Message) error {
		blockOnce.Do(func() {
			close(sendStarted)
			<-blockedCh
		})
		return nil
	})

	aDone := make(chan struct{})
	go func() {
		m.handleQuotaRequest(candA.sess, &millv1.QuotaRequest{
			RequestId: "req-A",
			Operation: millv1.QuotaOperation_QUOTA_OPERATION_RESERVE,
			Kind:      string(quota.KindNixCache),
			Key:       "narhash-A",
			LeaseId:   leaseIDA,
			Resources: map[string]int64{"cache_storage_bytes": 4096},
		})
		close(aDone)
	}()
	<-sendStarted

	candB.sess.enc = scriptedEncoder(func(msg *millproto.Message) error {
		return nil
	})

	doneCh := make(chan struct{})
	go func() {
		m.handleQuotaRequest(candB.sess, &millv1.QuotaRequest{
			RequestId: "req-B",
			Operation: millv1.QuotaOperation_QUOTA_OPERATION_RESERVE,
			Kind:      string(quota.KindNixCache),
			Key:       "narhash-B",
			LeaseId:   leaseIDB,
			Resources: map[string]int64{"cache_storage_bytes": 4096},
		})
		close(doneCh)
	}()

	select {
	case <-doneCh:
	case <-time.After(2 * time.Second):
		t.Fatal("unrelated cache reserve blocked on another session's response")
	}

	close(blockedCh)
	select {
	case <-aDone:
	case <-time.After(2 * time.Second):
		t.Fatal("blocked response did not finish after release")
	}
}
