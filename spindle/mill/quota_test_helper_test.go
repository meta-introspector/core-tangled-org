package mill

import (
	"testing"
	"time"

	"tangled.org/core/spindle/db"
	"tangled.org/core/spindle/quota"
	"tangled.org/core/workflow"
)

// fair manager over the real store with no limits configured, so tests keep
// the quota path live without any subject hitting a ceiling
func testQuotaManager(t *testing.T, bdb *db.DB) *quota.Manager {
	t.Helper()
	qm := quota.NewManager(db.NewQuotaStore(bdb, quota.Defaults{}), 20*time.Millisecond, nil)
	t.Cleanup(qm.Close)
	return qm
}

// manager whose repo limits are exactly the given resources, used to force a
// denial without touching the store's internals
func testLimitedQuotaManager(t *testing.T, bdb *db.DB, defaults quota.Resources) *quota.Manager {
	t.Helper()
	qm := quota.NewManager(db.NewQuotaStore(bdb, quota.Defaults{
		quota.ScopeRepo: defaults,
		quota.ScopeUser: defaults,
	}), 20*time.Millisecond, nil)
	t.Cleanup(qm.Close)
	return qm
}

// pipeline metadata carrying the identity every engine now demands, and the
// only place the mill is allowed to learn who to charge
func testPipeline() workflow.PipelineSpec {
	repoDID := "did:plc:testrepo"
	return workflow.PipelineSpec{
		TriggerMetadata: &workflow.TriggerMetadata{
			Repo: &workflow.TriggerRepo{
				Knot:    "knot.test",
				Did:     "did:plc:testowner",
				RepoDid: &repoDID,
			},
		},
	}
}
