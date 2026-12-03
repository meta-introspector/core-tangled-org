package db

import (
	"errors"
	"strings"

	"tangled.org/core/spindle/models"
)

type FinishedLog struct {
	LeaseID  string
	Workflow string
	Ref      string
	Hash     string
}

func (d *DB) GetFinishedLog(repoDID string, wid models.WorkflowId) (*FinishedLog, error) {
	if err := validateWorkflowIdentity(wid); err != nil {
		return nil, err
	}
	var fl FinishedLog
	var archiveRepoDID string
	err := d.QueryRow(
		`select a.lease_id, a.workflow, a.ref, a.hash, a.repo_did
		 from mill_artifacts a join pipelines p on p.pipeline_id = a.pipeline_id
		 where p.repo_did = ? and p.repo_did <> '' and a.pipeline_id = ? and a.workflow = ?
		 order by a.id desc limit 1`,
		repoDID, string(wid.PipelineId), wid.Name,
	).Scan(&fl.LeaseID, &fl.Workflow, &fl.Ref, &fl.Hash, &archiveRepoDID)
	if err != nil {
		return nil, err
	}
	if strings.HasPrefix(fl.Ref, "logs/") && strings.Count(fl.Ref, "/") > 1 &&
		(archiveRepoDID == "" || fl.Ref != models.LogArtifactRef(archiveRepoDID, fl.LeaseID)) {
		return nil, errors.New("archived log key does not match the repository")
	}
	return &fl, nil
}

func (d *DB) SaveArtifactRef(leaseID, repoDid string, wid models.WorkflowId, ref, hash string) error {
	if err := validateWorkflowIdentity(wid); err != nil {
		return err
	}
	_, err := d.Exec(
		`insert into mill_artifacts (lease_id, repo_did, pipeline_id, workflow, ref, hash)
		 values (?, ?, ?, ?, ?, ?)`,
		leaseID, repoDid, string(wid.PipelineId), wid.Name, ref, hash,
	)
	return err
}

func validateWorkflowIdentity(wid models.WorkflowId) error {
	if wid.PipelineId == "" || wid.Name == "" {
		return errors.New("incomplete workflow identity")
	}
	return nil
}
