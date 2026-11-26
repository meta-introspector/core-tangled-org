package xrpc

import (
	"context"
	"fmt"

	"github.com/bluesky-social/indigo/atproto/syntax"
	"tangled.org/core/api/org_tangled"
	"tangled.org/core/spindle/models"
	"tangled.org/core/spindle/observability"
	pipelinecodec "tangled.org/core/spindle/pipeline"
	"tangled.org/core/workflow"
)

func normalizeOrgTriggerKinds(triggers []string) []string {
	out := make([]string, 0, len(triggers))
	for _, trigger := range triggers {
		switch trigger {
		case pipelinecodec.TriggerNSIDPush:
			trigger = string(workflow.TriggerKindPush)
		case pipelinecodec.TriggerNSIDPullRequest:
			trigger = string(workflow.TriggerKindPullRequest)
		case pipelinecodec.TriggerNSIDManual:
			trigger = string(workflow.TriggerKindManual)
		case pipelinecodec.TriggerNSIDSchedule:
			trigger = string(workflow.TriggerKindSchedule)
		default:
			trigger = "\x00" + trigger
		}
		out = append(out, trigger)
	}
	return out
}

func toOrgPipeline(record *models.PipelineRecord) (*org_tangled.CiDefs_Pipeline, error) {
	if record == nil {
		return nil, nil
	}
	trigger, err := orgPipelineTrigger(record)
	if err != nil {
		return nil, err
	}
	workflows := make([]*org_tangled.CiDefs_WorkflowRun, 0, len(record.Workflows))
	for _, workflow := range record.Workflows {
		if workflow == nil {
			continue
		}
		definition, err := toOrgWorkflowDefinition(workflow.Definition)
		if err != nil {
			return nil, fmt.Errorf("pipeline %s workflow %q: %w", record.ID, workflow.ID, err)
		}
		name := workflow.Name
		workflows = append(workflows, &org_tangled.CiDefs_WorkflowRun{
			Definition: definition,
			Error:      workflow.Error,
			FinishedAt: workflow.FinishedAt,
			Id:         workflow.ID,
			Name:       &name,
			StartedAt:  workflow.StartedAt,
			Status:     workflow.Status,
		})
	}
	createdAt := record.CreatedAt
	return &org_tangled.CiDefs_Pipeline{
		Commit:     record.Commit,
		CreatedAt:  &createdAt,
		Id:         string(record.ID),
		Repo:       record.RepoDID,
		SourceRepo: record.SourceRepo,
		Trigger:    trigger,
		Workflows:  workflows,
	}, nil
}

func (x *Xrpc) toOrgPipelines(ctx context.Context, records []*models.PipelineRecord) []*org_tangled.CiDefs_Pipeline {
	out := make([]*org_tangled.CiDefs_Pipeline, 0, len(records))
	for _, record := range records {
		pipeline, err := toOrgPipeline(record)
		if err != nil {
			x.Logger.WarnContext(ctx, "leaving a pipeline out of the list", "pipeline", record.ID, "err", err)
			continue
		}
		if pipeline != nil {
			out = append(out, pipeline)
		}
	}
	return out
}

func toOrgWorkflowDefinition(definition *models.WorkflowDefinition) (*org_tangled.CiDefs_Workflow, error) {
	if definition == nil {
		return nil, fmt.Errorf("missing definition")
	}
	var source org_tangled.CiDefs_Workflow_Source
	switch {
	case definition.Source.File != nil:
		file := definition.Source.File
		mapped := &org_tangled.CiDefs_FileSource{
			Repo: file.Repo, Commit: file.Commit, Path: file.Path,
		}
		if file.Lines != nil {
			mapped.Lines = &org_tangled.CiDefs_LineRange{Start: file.Lines.Start, End: file.Lines.End}
		}
		source.CiDefs_FileSource = mapped
	case definition.Source.External != nil:
		external := definition.Source.External
		mapped := &org_tangled.CiDefs_ExternalSource{Link: external.Link}
		if external.Name != "" {
			mapped.Name = &external.Name
		}
		source.CiDefs_ExternalSource = mapped
	default:
		return nil, fmt.Errorf("missing definition source")
	}
	mapped := &org_tangled.CiDefs_Workflow{
		Hash: definition.Hash, Id: definition.ID, Source: &source,
		Triggers: append([]string{}, definition.Triggers...),
	}
	if definition.Name != "" {
		mapped.Name = &definition.Name
	}
	return mapped, nil
}

func orgPipelineTrigger(record *models.PipelineRecord) (*org_tangled.CiDefs_Pipeline_Trigger, error) {
	switch {
	case record.Trigger.Push != nil:
		push := record.Trigger.Push
		return &org_tangled.CiDefs_Pipeline_Trigger{EventPush: &org_tangled.EventPush{
			Repo: record.RepoDID, Ref: push.Ref, OldSha: push.OldCommit, NewSha: push.NewCommit, Actor: push.Actor,
		}}, nil
	case record.Trigger.PullRequest != nil:
		pull := record.Trigger.PullRequest
		// a fork's branch is stored as "", which isn't a branch of this repo
		var sourceBranch *string
		if pull.SourceBranch != nil {
			sourceBranch = strptrOrNil(*pull.SourceBranch)
		}
		return &org_tangled.CiDefs_Pipeline_Trigger{EventPullRequest: &org_tangled.EventPullRequest{
			Action: pull.Action, Pull: pull.Pull, SourceRepo: pull.SourceRepo, SourceBranch: sourceBranch,
			SourceSha: strptrOrNil(pull.SourceCommit), TargetBranch: strptrOrNil(pull.TargetBranch),
		}}, nil
	case record.Trigger.Manual != nil:
		manual := record.Trigger.Manual
		inputs := make([]*org_tangled.CiTriggerManual_Pair, 0, len(manual.Inputs))
		for _, input := range manual.Inputs {
			if input != nil {
				inputs = append(inputs, &org_tangled.CiTriggerManual_Pair{Key: input.Key, Value: input.Value})
			}
		}
		return &org_tangled.CiDefs_Pipeline_Trigger{CiTriggerManual: &org_tangled.CiTriggerManual{
			Repo: record.RepoDID, Commit: record.Commit, Ref: manual.Ref, Inputs: inputs,
		}}, nil
	case record.Trigger.Schedule != nil:
		schedule := record.Trigger.Schedule
		return &org_tangled.CiDefs_Pipeline_Trigger{CiTriggerSchedule: &org_tangled.CiTriggerSchedule{
			Repo: record.RepoDID, Commit: record.Commit, Ref: schedule.Ref, ScheduledAt: schedule.ScheduledAt,
		}}, nil
	default:
		return nil, fmt.Errorf("pipeline %s has no supported trigger", record.ID)
	}
}

func (x *Xrpc) includePipelineVisibility(ctx context.Context, records ...*models.PipelineRecord) {
	visibility := observability.VisibilityFromContext(ctx)
	if visibility == observability.VisibilityPrivate {
		return
	}
	seen := make(map[string]struct{})
	for _, p := range records {
		if p != nil && p.PrivateRun {
			observability.SetRequestVisibility(ctx, observability.VisibilityPrivate)
			return
		}
		if p == nil || p.SourceRepo == nil || *p.SourceRepo == "" || *p.SourceRepo == p.RepoDID {
			continue
		}
		source := *p.SourceRepo
		if _, ok := seen[source]; ok {
			continue
		}
		seen[source] = struct{}{}
		visibility = visibility.Join(observability.RepoVisibility(ctx, x.Db, syntax.DID(source)))
		if visibility == observability.VisibilityPrivate {
			break
		}
	}
	if len(seen) != 0 {
		observability.SetRequestVisibility(ctx, visibility)
	}
}
