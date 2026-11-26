package db

import (
	"context"
	"database/sql"
	"encoding/json"
	"errors"
	"fmt"
	"time"

	"github.com/bluesky-social/indigo/atproto/syntax"

	"tangled.org/core/notifier"
	"tangled.org/core/spindle/config"
	"tangled.org/core/spindle/models"
	"tangled.org/core/workflow"
)

type JobRow struct {
	Id          int64
	Owner       string // the repo owner, or the repo itself if it isn't known yet
	RepoDid     string
	PipelineId  models.PipelineId
	SourceRepo  *workflow.TriggerRepo
	Tpl         workflow.PipelineSpec
	Traceparent string
	Tracestate  string
	CreatedAtNs int64
}

// the atomic check rejects a banned job before admission
var ErrBannedSubject = errors.New("subject is banned")

var (
	ErrOwnerPaused = errors.New("the repo's owner isn't admitted")
	ErrNotServed   = errors.New("the repo isn't served")
)

// owner is empty when the repo has no row
type EnqueueGuard func(q DBTX, repoDid, owner string) error

// pause and wipe write in the same tx as this check and can't slip in between
func Admitted(srv *config.Server) EnqueueGuard {
	return func(q DBTX, _, owner string) error {
		if owner == "" {
			return ErrNotServed
		}
		if enrolled, err := Enrolls(q, srv, syntax.DID(owner)); err != nil {
			return err
		} else if !enrolled {
			return ErrOwnerPaused
		}
		return nil
	}
}

func checkEnqueue(ctx context.Context, tx *sql.Tx, repoDid string, guards []EnqueueGuard) error {
	var owner sql.NullString
	if err := tx.QueryRowContext(ctx, `select owner from repos where repo_did = ?`, repoDid).Scan(&owner); err != nil && !errors.Is(err, sql.ErrNoRows) {
		return err
	}
	var banned bool
	if err := tx.QueryRowContext(ctx, `
		select exists(
		select 1 from bans
		where subject_did in (?, ?)
		)`, repoDid, owner.String).Scan(&banned); err != nil {
		return err
	}
	if banned {
		return ErrBannedSubject
	}
	for _, guard := range guards {
		if err := guard(tx, repoDid, owner.String); err != nil {
			return err
		}
	}
	return nil
}

// one tx, or a crash leaves a pipeline row that replayed pushes dedupe against.
// a blocked pipeline gets no job row until it is approved
func (d *DB) EnqueuePipeline(
	ctx context.Context,
	repoDid string,
	record *models.PipelineRecord,
	sourceRepo *workflow.TriggerRepo,
	tpl workflow.PipelineSpec,
	blocked bool,
	traceparent, tracestate string,
	n *notifier.Notifier,
	guards ...EnqueueGuard,
) error {
	tplJSON, err := json.Marshal(tpl)
	if err != nil {
		return err
	}

	enqueue := func() error {
		tx, err := d.BeginTx(ctx, nil)
		if err != nil {
			return err
		}
		defer tx.Rollback()

		if err := checkEnqueue(ctx, tx, repoDid, guards); err != nil {
			return err
		}

		var sourceRepoValue any
		if sourceRepoJSON := sourceRepoJson(sourceRepo); sourceRepoJSON != nil {
			sourceRepoValue = string(sourceRepoJSON)
		}
		var patchURI any
		if t := tpl.TriggerMetadata; t != nil && t.PullRequest != nil && t.PullRequest.Patch != nil {
			patchURI = *t.PullRequest.Patch
		}
		if err := insertPipeline(tx, record, string(tplJSON), sourceRepoValue, patchURI); err != nil {
			return err
		}

		status := models.StatusKindBlocked
		if !blocked {
			status = models.StatusKindPending
			createdAtNS := time.Now().UnixNano()
			if _, err = tx.ExecContext(ctx, `
				insert into jobs (
					repo_did, pipeline_id, source_repo, tpl,
					traceparent, tracestate, created_at, created_at_ns
				) values (?, ?, ?, ?, ?, ?, ?, ?)
			`, repoDid, record.ID, sourceRepoValue, string(tplJSON),
				traceparent, tracestate, time.Unix(0, createdAtNS).Unix(), createdAtNS,
			); err != nil {
				return err
			}
		}

		for _, workflow := range tpl.Workflows {
			if workflow == nil {
				continue
			}
			wid := models.WorkflowId{PipelineId: record.ID, Name: workflow.Name}
			if err := insertStatusTx(tx, wid, status, nil, nil); err != nil {
				return err
			}
		}
		return tx.Commit()
	}

	err = enqueue()
	if err != nil {
		return err
	}
	if n != nil {
		n.NotifyAll()
	}
	return nil
}

var ErrNotBlocked = errors.New("the pipeline has no blocked workflow")

// the workflows whose latest status is blocked
func blockedWorkflows(q DBTX, id models.PipelineId) ([]string, error) {
	rows, err := q.Query(`
		select s.workflow from workflow_statuses s
		where s.pipeline_id = ? and s.status = ? and s.id = (
			select max(id) from workflow_statuses
			where pipeline_id = s.pipeline_id and workflow = s.workflow
		)`, id, models.StatusKindBlocked)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	var blocked []string
	for rows.Next() {
		var name string
		if err := rows.Scan(&name); err != nil {
			return nil, err
		}
		blocked = append(blocked, name)
	}
	return blocked, rows.Err()
}

// what a pipeline was enqueued with. spec is nil for pipelines stored before specs were kept
type StoredPipeline struct {
	RepoDid    string
	Spec       *workflow.PipelineSpec
	SourceRepo *workflow.TriggerRepo
	PrivateRun bool
	// it was blocked when it was created, approved since or not
	NeededApproval bool
	// approving turns every blocked workflow pending at once. a cancel never does
	Approved bool
}

// an unknown pipeline comes back as sql.ErrNoRows
func (d *DB) GetStoredPipeline(id models.PipelineId) (*StoredPipeline, error) {
	var out StoredPipeline
	var spec, sourceRepo sql.NullString
	if err := d.QueryRow(
		`select repo_did, spec, source_repo, private_run from pipelines where pipeline_id = ?`, id,
	).Scan(&out.RepoDid, &spec, &sourceRepo, &out.PrivateRun); err != nil {
		return nil, err
	}
	if spec.Valid {
		out.Spec = &workflow.PipelineSpec{}
		if err := json.Unmarshal([]byte(spec.String), out.Spec); err != nil {
			return nil, err
		}
	}
	if sourceRepo.Valid {
		out.SourceRepo = &workflow.TriggerRepo{}
		if err := json.Unmarshal([]byte(sourceRepo.String), out.SourceRepo); err != nil {
			return nil, err
		}
	}
	err := d.QueryRow(
		`select
			exists(select 1 from workflow_statuses where pipeline_id = ? and status = ?),
			exists(select 1 from workflow_statuses where pipeline_id = ? and status = ?)`,
		id, models.StatusKindBlocked, id, models.StatusKindPending,
	).Scan(&out.NeededApproval, &out.Approved)
	return &out, err
}

// queues a blocked pipeline from the spec it stored. only the workflows still blocked turn
// pending, one cancelled meanwhile stays cancelled and the runner skips it. a pull that
// needed approval loses its source branch. that branch is what would make it trusted
func (d *DB) ApprovePipeline(
	ctx context.Context,
	repoDid string,
	id models.PipelineId,
	traceparent, tracestate string,
	n *notifier.Notifier,
	guards ...EnqueueGuard,
) error {
	tx, err := d.BeginTx(ctx, nil)
	if err != nil {
		return err
	}
	defer tx.Rollback()

	blocked, err := blockedWorkflows(tx, id)
	if err != nil {
		return err
	}
	if len(blocked) == 0 {
		return ErrNotBlocked
	}

	if err := checkEnqueue(ctx, tx, repoDid, guards); err != nil {
		return err
	}
	createdAtNS := time.Now().UnixNano()
	res, err := tx.ExecContext(ctx, `
		insert into jobs (
			repo_did, pipeline_id, source_repo, tpl,
			traceparent, tracestate, created_at, created_at_ns
		)
		select repo_did, pipeline_id, source_repo, json_replace(spec, '$.triggerMetadata.pullRequest.sourceBranch', ''), ?, ?, ?, ?
		from pipelines where pipeline_id = ? and repo_did = ? and spec is not null
	`, traceparent, tracestate, time.Unix(0, createdAtNS).Unix(), createdAtNS, id, repoDid)
	if err != nil {
		return err
	}
	if affected, err := res.RowsAffected(); err != nil {
		return err
	} else if affected == 0 {
		return fmt.Errorf("pipeline %s has no stored spec", id)
	}
	for _, name := range blocked {
		if err := insertStatusTx(tx, models.WorkflowId{PipelineId: id, Name: name}, models.StatusKindPending, nil, nil); err != nil {
			return err
		}
	}
	if err := tx.Commit(); err != nil {
		return err
	}
	if n != nil {
		n.NotifyAll()
	}
	return nil
}

// takes the oldest job of the owner with the fewest jobs running, so one
// owner's burst of pipelines can't hold every job worker
func (d *DB) DequeueJob(ctx context.Context, running map[string]int) (*JobRow, error) {
	tx, err := d.BeginTx(ctx, nil)
	if err != nil {
		return nil, err
	}
	defer tx.Rollback()

	// one step per repo with queued work, not per job
	rows, err := tx.QueryContext(ctx, `
		with recursive queued(repo_did) as (
			select min(repo_did) from jobs
			union all
			select (select min(repo_did) from jobs where repo_did > queued.repo_did)
			from queued where queued.repo_did is not null
		)
		select
			coalesce((select r.owner from repos r where r.repo_did = queued.repo_did limit 1), queued.repo_did),
			(select min(id) from jobs where repo_did = queued.repo_did)
		from queued where queued.repo_did is not null
	`)
	if err != nil {
		return nil, err
	}
	var owner string
	var id int64
	found := false
	for rows.Next() {
		var o string
		var i int64
		if err := rows.Scan(&o, &i); err != nil {
			rows.Close()
			return nil, err
		}
		if !found || running[o] < running[owner] || (running[o] == running[owner] && i < id) {
			owner, id, found = o, i, true
		}
	}
	if err := errors.Join(rows.Err(), rows.Close()); err != nil {
		return nil, err
	}
	if !found {
		return nil, nil
	}

	row := JobRow{Owner: owner}
	var sourceRepoStr *string
	var tplJson string
	err = tx.QueryRowContext(ctx, `
		delete from jobs where id = ?
		returning id, repo_did, pipeline_id, source_repo, tpl, traceparent, tracestate, created_at_ns
	`, id).Scan(&row.Id, &row.RepoDid, &row.PipelineId, &sourceRepoStr, &tplJson, &row.Traceparent, &row.Tracestate, &row.CreatedAtNs)
	if err != nil {
		return nil, err
	}
	// failing the pipeline has to commit with the delete, the job row is gone after
	decodeErr := json.Unmarshal([]byte(tplJson), &row.Tpl)
	if decodeErr == nil && sourceRepoStr != nil {
		row.SourceRepo = &workflow.TriggerRepo{}
		decodeErr = json.Unmarshal([]byte(*sourceRepoStr), row.SourceRepo)
	}
	if decodeErr != nil {
		if err := failPipelineTx(ctx, tx, string(row.PipelineId), "the queued job could not be read"); err != nil {
			return nil, err
		}
	}
	if err := tx.Commit(); err != nil {
		return nil, err
	}
	if decodeErr != nil {
		return nil, fmt.Errorf("job %d could not be read, its workflows are failed: %w", row.Id, decodeErr)
	}
	return &row, nil
}

func sourceRepoJson(sr *workflow.TriggerRepo) []byte {
	if sr == nil {
		return nil
	}
	b, _ := json.Marshal(sr)
	return b
}

func (d *DB) DeleteJobsByRepo(ctx context.Context, repoDid string) error {
	_, err := d.ExecContext(ctx, `delete from jobs where repo_did = ?`, repoDid)
	return err
}
