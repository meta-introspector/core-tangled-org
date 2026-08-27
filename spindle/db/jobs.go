package db

import (
	"context"
	"database/sql"
	"encoding/json"
	"errors"
	"time"

	"tangled.org/core/api/tangled"
	"tangled.org/core/eventstream"
	"tangled.org/core/notifier"
	"tangled.org/core/spindle/models"
)

type JobRow struct {
	Id             int64
	RepoDid        string
	PipelineIdKnot string
	PipelineIdRkey string
	SourceRepo     *tangled.Pipeline_TriggerRepo
	Tpl            tangled.Pipeline
	Traceparent    string
	Tracestate     string
	CreatedAtNs    int64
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

	enqueue := func(insert eventstream.Inserter) error {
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
				repo_did, pipeline_id_knot, pipeline_id_rkey, source_repo, tpl,
				traceparent, tracestate, created_at, created_at_ns
			) values (?, ?, ?, ?, ?, ?, ?, ?, ?)
		`, repoDid, pipelineID.Knot, pipelineID.Rkey, sourceRepoValue, string(tplJSON),
			traceparent, tracestate, time.Unix(0, createdAtNS).Unix(), createdAtNS,
		); err != nil {
			return err
		}

		if markPending {
			for _, workflow := range tpl.Workflows {
				if workflow == nil {
					continue
				}
				event, err := statusEvent(
					string(pipelineID.AtUri()),
					workflow.Name,
					string(models.StatusKindPending),
					nil,
					nil,
				)
				if err != nil {
					return err
				}
				if err := insert(tx, event); err != nil {
					return err
				}
			}
		}
		return tx.Commit()
	}

	if markPending {
		err = eventstream.WithClock(enqueue)
	} else {
		err = enqueue(nil)
	}
	if err != nil {
		return err
	}
	if markPending && n != nil {
		n.NotifyAll()
	}
	return nil
}
func (d *DB) DequeueJob(ctx context.Context) (*JobRow, error) {
	var row JobRow
	var sourceRepoStr *string
	var tplJson string
	err := d.QueryRowContext(ctx, `
		delete from jobs
		where id = (
			select id from jobs
			order by id asc
			limit 1
		)
		returning id, repo_did, pipeline_id_knot, pipeline_id_rkey, source_repo, tpl, traceparent, tracestate, created_at_ns
	`).Scan(&row.Id, &row.RepoDid, &row.PipelineIdKnot, &row.PipelineIdRkey, &sourceRepoStr, &tplJson, &row.Traceparent, &row.Tracestate, &row.CreatedAtNs)
	if err != nil {
		if err == sql.ErrNoRows {
			return nil, nil
		}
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
