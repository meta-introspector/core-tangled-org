package pipeline

import (
	"fmt"
	"time"

	"tangled.org/core/spindle/models"
	"tangled.org/core/workflow"
)

const (
	TriggerNSIDPush        = "org.tangled.event.push"
	TriggerNSIDPullRequest = "org.tangled.event.pullRequest"
	TriggerNSIDManual      = "org.tangled.ci.trigger.manual"
	TriggerNSIDSchedule    = "org.tangled.ci.trigger.schedule"
)

func FromTangled(id models.PipelineId, createdAt time.Time, raw workflow.PipelineSpec) (*models.PipelineRecord, error) {
	metadata := raw.TriggerMetadata
	if metadata == nil {
		return nil, fmt.Errorf("pipeline %s has no trigger metadata", id)
	}

	repoDID := ""
	if metadata.Repo != nil {
		if metadata.Repo.RepoDid != nil && *metadata.Repo.RepoDid != "" {
			repoDID = *metadata.Repo.RepoDid
		} else {
			repoDID = metadata.Repo.Did
		}
	}

	record := &models.PipelineRecord{
		ID:         id,
		RepoDID:    repoDID,
		SourceRepo: metadata.SourceRepo,
		CreatedAt:  createdAt.Format(time.RFC3339),
		Trigger: models.PipelineTrigger{
			Kind: metadata.Kind,
		},
		Workflows: make([]*models.PipelineWorkflow, 0, len(raw.Workflows)),
	}

	switch workflow.TriggerKind(metadata.Kind) {
	case workflow.TriggerKindPush:
		if metadata.Push == nil {
			return nil, fmt.Errorf("pipeline %s has no push trigger", id)
		}
		record.Commit = metadata.Push.NewSha
		record.Trigger.Push = &models.PipelinePushTrigger{
			Ref:       metadata.Push.Ref,
			NewCommit: metadata.Push.NewSha,
			OldCommit: metadata.Push.OldSha,
			Actor:     metadata.Actor,
		}
	case workflow.TriggerKindPullRequest:
		if metadata.PullRequest == nil {
			return nil, fmt.Errorf("pipeline %s has no pull request trigger", id)
		}
		record.Commit = metadata.PullRequest.SourceSha
		record.Trigger.PullRequest = &models.PipelinePullRequestTrigger{
			Action:       metadata.PullRequest.Action,
			SourceRepo:   metadata.SourceRepo,
			SourceBranch: &metadata.PullRequest.SourceBranch,
			SourceCommit: metadata.PullRequest.SourceSha,
			TargetBranch: metadata.PullRequest.TargetBranch,
			Pull:         metadata.PullRequest.Pull,
		}
	case workflow.TriggerKindManual:
		if metadata.Manual == nil {
			return nil, fmt.Errorf("pipeline %s has no manual trigger", id)
		}
		record.Commit = metadata.Manual.Sha
		record.Trigger.Manual = &models.PipelineManualTrigger{
			Ref:        metadata.Manual.Ref,
			SourceRepo: metadata.SourceRepo,
			Inputs:     inputPairs(metadata.Manual.Inputs),
		}
	case workflow.TriggerKindSchedule:
		if metadata.Schedule == nil {
			return nil, fmt.Errorf("pipeline %s has no schedule trigger", id)
		}
		record.Commit = metadata.Schedule.Sha
		record.Trigger.Schedule = &models.PipelineScheduleTrigger{
			Ref:         metadata.Schedule.Ref,
			ScheduledAt: metadata.Schedule.ScheduledAt,
			Sha:         metadata.Schedule.Sha,
		}
	default:
		return nil, fmt.Errorf("pipeline %s has unknown trigger kind %q", id, metadata.Kind)
	}

	sourceRepo := record.RepoDID
	if record.SourceRepo != nil && *record.SourceRepo != "" {
		sourceRepo = *record.SourceRepo
	}
	for _, rawWorkflow := range raw.Workflows {
		if rawWorkflow == nil {
			continue
		}
		definition, err := FileDefinition(workflow.RawWorkflow{Name: rawWorkflow.Name, File: rawWorkflow.File, Contents: []byte(rawWorkflow.Raw)}, sourceRepo, record.Commit)
		if err != nil {
			return nil, fmt.Errorf("pipeline %s workflow %q: %w", id, rawWorkflow.Name, err)
		}
		record.Workflows = append(record.Workflows, &models.PipelineWorkflow{
			ID:         rawWorkflow.Name,
			Name:       rawWorkflow.Name,
			Definition: definition,
			Status:     string(models.StatusKindPending),
		})
	}
	return record, nil
}

func FileDefinition(raw workflow.RawWorkflow, repo, commit string) (*models.WorkflowDefinition, error) {
	parsed, err := workflow.FromFile(raw.Name, raw.Contents)
	if err != nil {
		return nil, err
	}
	return &models.WorkflowDefinition{
		ID:   raw.Name,
		Name: raw.Name,
		Source: models.WorkflowDefinitionSource{File: &models.WorkflowFileSource{
			Repo:   repo,
			Commit: commit,
			Path:   workflow.WorkflowDir + "/" + raw.SourceFile(),
		}},
		Triggers: declaredTriggerNSIDs(parsed),
	}, nil
}

func declaredTriggerNSIDs(definition workflow.Workflow) []string {
	out := make([]string, 0)
	for _, constraint := range definition.When {
		for _, event := range constraint.Event {
			switch event {
			case string(workflow.TriggerKindPush):
				event = TriggerNSIDPush
			case string(workflow.TriggerKindPullRequest):
				event = TriggerNSIDPullRequest
			case string(workflow.TriggerKindManual):
				event = TriggerNSIDManual
			case string(workflow.TriggerKindSchedule):
				event = TriggerNSIDSchedule
			}
			out = append(out, event)
		}
	}
	return out
}

func inputPairs(inputs []*workflow.TriggerPair) []*models.PipelineInputPair {
	out := make([]*models.PipelineInputPair, 0, len(inputs))
	for _, input := range inputs {
		if input != nil {
			out = append(out, &models.PipelineInputPair{Key: input.Key, Value: input.Value})
		}
	}
	return out
}
