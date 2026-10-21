package db

import (
	"time"

	"tangled.org/core/notifier"
	"tangled.org/core/spindle/models"
)

// a job row is deleted when a worker takes it, so a workflow still pending or running with no
// job row and no mill lease belongs to a process that died. call it before the workers start
func (d *DB) FailOrphanedWorkflows(n *notifier.Notifier) (int64, error) {
	res, err := d.Exec(`
		insert into workflow_statuses (pipeline_id, workflow, status, error, exit_code, created_at)
		select ws.pipeline_id, ws.workflow, ?, ?, -1, ?
		from workflow_statuses ws
		where ws.status in ('pending', 'running')
		  and ws.id = (
			select max(latest.id) from workflow_statuses latest
			where latest.pipeline_id = ws.pipeline_id and latest.workflow = ws.workflow
		  )
		  and ws.pipeline_id not in (select pipeline_id from jobs)
		  and (ws.pipeline_id, ws.workflow) not in (select pipeline_id, workflow from mill_leases)`,
		string(models.StatusKindFailed), "spindle restarted before this workflow finished", time.Now().Format(time.RFC3339Nano),
	)
	if err != nil {
		return 0, err
	}
	failed, err := res.RowsAffected()
	if err == nil && failed > 0 {
		n.NotifyAll()
	}
	return failed, err
}
