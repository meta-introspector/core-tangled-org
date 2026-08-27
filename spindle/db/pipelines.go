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

	// mapToCiPipeline issues nested queries, so rows must be fully drained and
	// released before mapping; the pool is a single connection and would
	// otherwise deadlock
	var rawRows []struct {
		rkey      string
		eventJson string
		created   int64
	}
	for rows.Next() {
		var row struct {
			rkey      string
			eventJson string
			created   int64
		}
		if err := rows.Scan(&row.rkey, &row.eventJson, &row.created); err != nil {
			rows.Close()
			return nil, "", 0, err
		}
		rawRows = append(rawRows, row)
	}
	if err := rows.Err(); err != nil {
		rows.Close()
		return nil, "", 0, err
	}
	rows.Close()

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
	}

	nextCursor := ""
	if len(pipelines) == limit {
		nextCursor = strconv.FormatInt(lastId, 10)
	}

	return pipelines, nextCursor, total, nil
}

// GetPipelineWithKnot also returns the knot the pipeline was created on, which
// subscribePipelineLogs needs to locate the workflow log file.
func (d *DB) GetPipelineWithKnot(ctx context.Context, rkey string) (*tangled.CiPipeline, string, error) {
	var payload, knot string
	if err := d.QueryRowContext(ctx,
		`select payload, knot from pipelines where rkey = ?`, rkey,
	).Scan(&payload, &knot); err != nil {
		return nil, "", err
	}

	var p tangled.CiPipeline
	if err := json.Unmarshal([]byte(payload), &p); err != nil {
		return nil, "", err
	}

	if err := d.applyStatuses(ctx, []*tangled.CiPipeline{&p}); err != nil {
		return nil, "", err
	}
	return &p, knot, nil
}

func (d *DB) GetPipeline(ctx context.Context, rkey string) (*tangled.CiPipeline, error) {
	p, _, err := d.GetPipelineWithKnot(ctx, rkey)
	return p, err
}

// mapToCiPipeline converts a compiled legacy pipeline into the sh.tangled.ci.pipeline
// payload we store, plus the columns we index on. workflow statuses in the returned
// payload are always "pending": the read path overwrites them from workflow_statuses,
// so the payload never has to be rewritten as a pipeline progresses.
//
// kind is taken straight from raw.TriggerMetadata.Kind, which already holds the
// workflow.TriggerKind vocabulary the queryPipelines `kinds` param uses. Producing it
// in the same switch as the trigger union keeps the two from disagreeing.
func mapToCiPipeline(rkey string, createdAt time.Time, raw tangled.Pipeline) (*tangled.CiPipeline, workflow.TriggerKind) {
	createdAtStr := createdAt.Format(time.RFC3339)

	var repoDidStr string
	if raw.TriggerMetadata != nil && raw.TriggerMetadata.Repo != nil {
		if rd := raw.TriggerMetadata.Repo.RepoDid; rd != nil && *rd != "" {
			repoDidStr = *rd
		} else {
			repoDidStr = raw.TriggerMetadata.Repo.Did
		}
	}

	commitSha := ""
	var trigger tangled.CiPipeline_Trigger
	var kind workflow.TriggerKind

	if raw.TriggerMetadata != nil {
		kind = workflow.TriggerKind(raw.TriggerMetadata.Kind)
		switch kind {
		case workflow.TriggerKindPush:
			if raw.TriggerMetadata.Push != nil {
				commitSha = raw.TriggerMetadata.Push.NewSha
				trigger.CiTrigger_Push = &tangled.CiTrigger_Push{
					NewSha: raw.TriggerMetadata.Push.NewSha,
					OldSha: raw.TriggerMetadata.Push.OldSha,
					Ref:    raw.TriggerMetadata.Push.Ref,
				}
			}
		case workflow.TriggerKindPullRequest:
			if raw.TriggerMetadata.PullRequest != nil {
				commitSha = raw.TriggerMetadata.PullRequest.SourceSha
				trigger.CiTrigger_PullRequest = &tangled.CiTrigger_PullRequest{
					Action:       raw.TriggerMetadata.PullRequest.Action,
					SourceBranch: &raw.TriggerMetadata.PullRequest.SourceBranch,
					SourceRepo:   raw.TriggerMetadata.SourceRepo,
					SourceSha:    raw.TriggerMetadata.PullRequest.SourceSha,
					TargetBranch: raw.TriggerMetadata.PullRequest.TargetBranch,
					Pull:         raw.TriggerMetadata.PullRequest.Pull,
				}
			}
		case workflow.TriggerKindManual:
			if raw.TriggerMetadata.Manual != nil {
				commitSha = raw.TriggerMetadata.Manual.Sha
				trigger.CiTrigger_Manual = &tangled.CiTrigger_Manual{
					Inputs:     pipelinePairsToCiTriggerPairs(raw.TriggerMetadata.Manual.Inputs),
					Ref:        raw.TriggerMetadata.Manual.Ref,
					Sha:        raw.TriggerMetadata.Manual.Sha,
					SourceRepo: raw.TriggerMetadata.SourceRepo,
				}
			}
		}
	}

	workflows := make([]*tangled.CiPipeline_Workflow, 0, len(raw.Workflows))
	for _, wf := range raw.Workflows {
		if wf == nil {
			continue
		}

		// NOTE: workflow statuses will be filled from caller
		workflows = append(workflows, &tangled.CiPipeline_Workflow{
			Id:         wf.Name,
			Name:       wf.Name,
			Status:     string(models.StatusKindPending),
			StartedAt:  nil,
			FinishedAt: nil,
			Error:      nil,
		})
	}

	var sourceRepo *string
	if raw.TriggerMetadata != nil {
		sourceRepo = raw.TriggerMetadata.SourceRepo
	}

	return &tangled.CiPipeline{
		Id:         rkey,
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

// knot is stored only because the workflow log path still embeds it; it is not
// part of pipeline identity and nothing resolves or dials it.
func (d *DB) CreatePipeline(id models.PipelineId, raw tangled.Pipeline) error {
	p, kind := mapToCiPipeline(id.Rkey, time.Now(), raw)
	payload, err := json.Marshal(p)
	if err != nil {
		return err
	}
	_, err = d.Exec(
		`insert into pipelines (rkey, knot, repo_did, commit_sha, kind, payload) values (?, ?, ?, ?, ?, ?)`,
		id.Rkey, id.Knot, p.Repo, p.Commit, string(kind), string(payload),
	)
	return err
}

// applyStatuses overlays live workflow status onto stored payloads with a single
// query for the whole page, replacing the old per-workflow GetStatus +
// GetWorkflowTimes fan-out. CiPipeline.Id is the rkey, so no parallel slice.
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
	Rkey     string
	Workflow string
}

type wfStatus struct {
	Status     string
	Error      *string
	StartedAt  *string
	FinishedAt *string
}

func (d *DB) workflowStatuses(ctx context.Context, rkeys []string) (map[wfKey]wfStatus, error) {
	filter := orm.FilterIn("rkey", rkeys)
	rows, err := d.QueryContext(ctx,
		`select rkey, workflow, status, error, created_at
		 from workflow_statuses
		 where `+filter.Condition()+`
		 order by id asc`, filter.Arg()...)
	if err != nil {
		return nil, err
	}
	defer rows.Close()

	out := make(map[wfKey]wfStatus)
	for rows.Next() {
		var rkey, wfName, status, createdAt string
		var wfError *string
		if err := rows.Scan(&rkey, &wfName, &status, &wfError, &createdAt); err != nil {
			return nil, err
		}

		k := wfKey{rkey, wfName}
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
