package db

import (
	"context"
	"database/sql"
	"encoding/json"
	"errors"
	"time"

	"tangled.org/core/api/tangled"
	"tangled.org/core/notifier"
	"tangled.org/core/spindle/models"
)

type JobRow struct {
	Id          int64
	Owner       string // the repo owner, or the repo itself if it isn't known yet
	RepoDid     string
	PipelineId  models.PipelineId
	SourceRepo  *tangled.Pipeline_TriggerRepo
	Tpl         tangled.Pipeline
	Traceparent string
	Tracestate  string
	CreatedAtNs int64
}

// the atomic check rejects a banned job before admission
var ErrBannedSubject = errors.New("subject is banned")

func (d *DB) EnqueueJob(
	ctx context.Context,
	repoDid string,
	pipelineID models.PipelineId,
	sourceRepo *tangled.Pipeline_TriggerRepo,
	tpl tangled.Pipeline,
	traceparent, tracestate string,
) error {
	return d.enqueueJob(ctx, repoDid, pipelineID, sourceRepo, tpl, traceparent, tracestate, nil, false)
}

func (d *DB) EnqueueJobWithPending(
	ctx context.Context,
	repoDid string,
	pipelineID models.PipelineId,
	sourceRepo *tangled.Pipeline_TriggerRepo,
	tpl tangled.Pipeline,
	traceparent, tracestate string,
	n *notifier.Notifier,
) error {
	return d.enqueueJob(ctx, repoDid, pipelineID, sourceRepo, tpl, traceparent, tracestate, n, true)
}

func (d *DB) enqueueJob(
	ctx context.Context,
	repoDid string,
	pipelineID models.PipelineId,
	sourceRepo *tangled.Pipeline_TriggerRepo,
	tpl tangled.Pipeline,
	traceparent, tracestate string,
	n *notifier.Notifier,
	markPending bool,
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

		createdAtNS := time.Now().UnixNano()
		var sourceRepoValue any
		if sourceRepoJSON := sourceRepoJson(sourceRepo); sourceRepoJSON != nil {
			sourceRepoValue = string(sourceRepoJSON)
		}
		if _, err = tx.ExecContext(ctx, `
			insert into jobs (
				repo_did, pipeline_id, source_repo, tpl,
				traceparent, tracestate, created_at, created_at_ns
			) values (?, ?, ?, ?, ?, ?, ?, ?)
		`, repoDid, pipelineID, sourceRepoValue, string(tplJSON),
			traceparent, tracestate, time.Unix(0, createdAtNS).Unix(), createdAtNS,
		); err != nil {
			return err
		}

		if markPending {
			for _, workflow := range tpl.Workflows {
				if workflow == nil {
					continue
				}
				wid := models.WorkflowId{PipelineId: pipelineID, Name: workflow.Name}
				if err := insertStatusTx(tx, wid, models.StatusKindPending, nil, nil); err != nil {
					return err
				}
			}
		}
		return tx.Commit()
	}

	err = enqueue()
	if err != nil {
		return err
	}
	if markPending && n != nil {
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

	rows, err := tx.QueryContext(ctx, `
		select owner, min(id) from (
			select id, coalesce(
				(select r.owner from repos r where r.repo_did = jobs.repo_did limit 1),
				repo_did
			) as owner
			from jobs
		)
		group by owner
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
	if err := tx.Commit(); err != nil {
		return nil, err
	}
	if err := json.Unmarshal([]byte(tplJson), &row.Tpl); err != nil {
		return nil, err
	}
	if sourceRepoStr != nil {
		row.SourceRepo = &tangled.Pipeline_TriggerRepo{}
		if err := json.Unmarshal([]byte(*sourceRepoStr), row.SourceRepo); err != nil {
			return nil, err
		}
	}
	return &row, nil
}

func sourceRepoJson(sr *tangled.Pipeline_TriggerRepo) []byte {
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
