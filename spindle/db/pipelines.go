package db

import (
	"context"
	"encoding/json"
	"strconv"
	"strings"
	"time"

	"tangled.org/core/api/tangled"
	"tangled.org/core/orm"
	"tangled.org/core/spindle/models"
	"tangled.org/core/workflow"
)

func (d *DB) QueryPipelines(ctx context.Context, repoDid string, commits []string, cursor string, kinds []string, limit int) ([]*tangled.CiPipeline, string, int64, error) {
	if limit <= 0 {
		limit = 30
	}

	filters := []orm.Filter{orm.FilterEq("repo_did", repoDid)}
	// only filter when asked: FilterIn compiles an empty slice to `1 = 0`
	if len(commits) > 0 {
		filters = append(filters, orm.FilterIn("commit_sha", commits))
	}
	if len(kinds) > 0 {
		filters = append(filters, orm.FilterIn("kind", kinds))
	}

	var conditions []string
	var args []any
	for _, filter := range filters {
		conditions = append(conditions, filter.Condition())
		args = append(args, filter.Arg()...)
	}
	whereClause := " where " + strings.Join(conditions, " and ")

	var total int64
	if err := d.QueryRowContext(ctx,
		`select count(*) from pipelines`+whereClause, args...).Scan(&total); err != nil {
		return nil, "", 0, err
	}

	// the cursor bounds the page but not the total, so it joins after the count
	if cursor != "" {
		if cVal, err := strconv.ParseInt(cursor, 10, 64); err == nil {
			filter := orm.FilterLt("id", cVal)
			conditions = append(conditions, filter.Condition())
			args = append(args, filter.Arg()...)
			whereClause = " where " + strings.Join(conditions, " and ")
		}
	}
	args = append(args, limit)

	rows, err := d.QueryContext(ctx,
		`select id, payload from pipelines`+whereClause+` order by id desc limit ?`, args...)
	if err != nil {
		return nil, "", 0, err
	}
	defer rows.Close()

	var pipelines []*tangled.CiPipeline
	var lastId int64

	for rows.Next() {
		var id int64
		var payload string
		if err := rows.Scan(&id, &payload); err != nil {
			return nil, "", 0, err
		}
		var p tangled.CiPipeline
		if err := json.Unmarshal([]byte(payload), &p); err != nil {
			continue
		}
		lastId = id
		pipelines = append(pipelines, &p)
	}
	if err := rows.Err(); err != nil {
		return nil, "", 0, err
	}

	if err := d.applyStatuses(ctx, pipelines); err != nil {
		return nil, "", 0, err
	}

	nextCursor := ""
	if len(pipelines) == limit {
		nextCursor = strconv.FormatInt(lastId, 10)
	}

	return pipelines, nextCursor, total, nil
}

func (d *DB) GetPipeline(ctx context.Context, id models.PipelineId) (*tangled.CiPipeline, error) {
	var payload string
	if err := d.QueryRowContext(ctx,
		`select payload from pipelines where pipeline_id = ?`, id,
	).Scan(&payload); err != nil {
		return nil, err
	}

	var p tangled.CiPipeline
	if err := json.Unmarshal([]byte(payload), &p); err != nil {
		return nil, err
	}

	if err := d.applyStatuses(ctx, []*tangled.CiPipeline{&p}); err != nil {
		return nil, err
	}
	return &p, nil
}

// mapToCiPipeline stores the initial status; reads overlay live workflow_statuses rows.
func mapToCiPipeline(id models.PipelineId, createdAt time.Time, raw tangled.Pipeline) (*tangled.CiPipeline, workflow.TriggerKind) {
	createdAtStr := createdAt.Format(time.RFC3339)
	metadata := raw.TriggerMetadata

	var repoDidStr string
	if metadata != nil && metadata.Repo != nil {
		if rd := metadata.Repo.RepoDid; rd != nil && *rd != "" {
			repoDidStr = *rd
		} else {
			repoDidStr = metadata.Repo.Did
		}
	}

	commitSha := ""
	var trigger tangled.CiPipeline_Trigger
	var kind workflow.TriggerKind

	if metadata != nil {
		kind = workflow.TriggerKind(metadata.Kind)
		switch kind {
		case workflow.TriggerKindPush:
			if metadata.Push != nil {
				commitSha = metadata.Push.NewSha
				trigger.CiTrigger_Push = &tangled.CiTrigger_Push{
					NewSha: metadata.Push.NewSha,
					OldSha: metadata.Push.OldSha,
					Ref:    metadata.Push.Ref,
				}
			}
		case workflow.TriggerKindPullRequest:
			if metadata.PullRequest != nil {
				commitSha = metadata.PullRequest.SourceSha
				trigger.CiTrigger_PullRequest = &tangled.CiTrigger_PullRequest{
					Action:       metadata.PullRequest.Action,
					SourceBranch: &metadata.PullRequest.SourceBranch,
					SourceRepo:   metadata.SourceRepo,
					SourceSha:    metadata.PullRequest.SourceSha,
					TargetBranch: metadata.PullRequest.TargetBranch,
					Pull:         metadata.PullRequest.Pull,
				}
			}
		case workflow.TriggerKindManual:
			if metadata.Manual != nil {
				commitSha = metadata.Manual.Sha
				trigger.CiTrigger_Manual = &tangled.CiTrigger_Manual{
					Inputs:     pipelinePairsToCiTriggerPairs(metadata.Manual.Inputs),
					Ref:        metadata.Manual.Ref,
					Sha:        metadata.Manual.Sha,
					SourceRepo: metadata.SourceRepo,
				}
			}
		}
	}

	workflows := make([]*tangled.CiPipeline_Workflow, 0, len(raw.Workflows))
	for _, wf := range raw.Workflows {
		if wf == nil {
			continue
		}

		workflows = append(workflows, &tangled.CiPipeline_Workflow{
			Id:     wf.Name,
			Name:   wf.Name,
			Status: string(models.StatusKindPending),
		})
	}

	var sourceRepo *string
	if metadata != nil {
		sourceRepo = metadata.SourceRepo
	}

	return &tangled.CiPipeline{
		Id:         string(id),
		Commit:     commitSha,
		Repo:       repoDidStr,
		CreatedAt:  &createdAtStr,
		Trigger:    &trigger,
		Workflows:  workflows,
		SourceRepo: sourceRepo,
	}, kind
}

func pipelinePairsToCiTriggerPairs(inputs []*tangled.Pipeline_Pair) []*tangled.CiTrigger_Pair {
	if len(inputs) == 0 {
		return nil
	}
	pairs := make([]*tangled.CiTrigger_Pair, 0, len(inputs))
	for _, input := range inputs {
		if input == nil {
			continue
		}
		pairs = append(pairs, &tangled.CiTrigger_Pair{
			Key:   input.Key,
			Value: input.Value,
		})
	}
	return pairs
}

func (d *DB) CreatePipeline(id models.PipelineId, raw tangled.Pipeline) error {
	p, kind := mapToCiPipeline(id, time.Now(), raw)
	payload, err := json.Marshal(p)
	if err != nil {
		return err
	}
	_, err = d.Exec(
		`insert into pipelines (pipeline_id, repo_did, commit_sha, kind, payload) values (?, ?, ?, ?, ?)`,
		id, p.Repo, p.Commit, string(kind), string(payload),
	)
	return err
}

// applyStatuses overlays the latest workflow statuses onto stored pipelines.
func (d *DB) applyStatuses(ctx context.Context, pipelines []*tangled.CiPipeline) error {
	if len(pipelines) == 0 {
		return nil
	}

	rkeys := make([]string, 0, len(pipelines))
	for _, p := range pipelines {
		rkeys = append(rkeys, p.Id)
	}

	statuses, err := d.workflowStatuses(ctx, rkeys)
	if err != nil {
		return err
	}

	for _, p := range pipelines {
		for _, wf := range p.Workflows {
			if wf == nil {
				continue
			}
			st, ok := statuses[wfKey{p.Id, wf.Name}]
			if !ok {
				continue
			}
			wf.Status = st.Status
			wf.Error = st.Error
			wf.StartedAt = st.StartedAt
			wf.FinishedAt = st.FinishedAt
		}
	}
	return nil
}

type wfKey struct {
	PipelineID string
	Workflow   string
}

type wfStatus struct {
	Status     string
	Error      *string
	StartedAt  *string
	FinishedAt *string
}

func (d *DB) workflowStatuses(ctx context.Context, pipelineIDs []string) (map[wfKey]wfStatus, error) {
	filter := orm.FilterIn("pipeline_id", pipelineIDs)
	rows, err := d.QueryContext(ctx,
		`select pipeline_id, workflow, status, error, created_at
		 from workflow_statuses
		 where `+filter.Condition()+`
		 order by id asc`, filter.Arg()...)
	if err != nil {
		return nil, err
	}
	defer rows.Close()

	out := make(map[wfKey]wfStatus)
	for rows.Next() {
		var pipelineID, wfName, status, createdAt string
		var wfError *string
		if err := rows.Scan(&pipelineID, &wfName, &status, &wfError, &createdAt); err != nil {
			return nil, err
		}

		k := wfKey{pipelineID, wfName}
		st := out[k]

		// rows arrive in insertion order, so the last one wins for the current status
		st.Status = status
		st.Error = wfError

		switch kind := models.StatusKind(status); {
		case kind == models.StatusKindRunning:
			// the first running row is when the workflow actually started
			if st.StartedAt == nil {
				at := createdAt
				st.StartedAt = &at
			}
		case kind.IsFinish():
			at := createdAt
			st.FinishedAt = &at
		}

		out[k] = st
	}
	return out, rows.Err()
}
