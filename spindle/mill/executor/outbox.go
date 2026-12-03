package executor

import (
	"context"
	"crypto/rand"
	"encoding/hex"
	"fmt"
	"os"
	"time"

	"google.golang.org/protobuf/proto"
	"tangled.org/core/spindle/db"
	"tangled.org/core/spindle/engine"
	millproto "tangled.org/core/spindle/mill/proto"
	millv1 "tangled.org/core/spindle/mill/proto/gen"
	"tangled.org/core/spindle/models"
)

const (
	maxBatchBytes  = 4 * 1024 * 1024
	maxBatchEvents = 128
)

func generateEpoch() string {
	var b [8]byte
	_, _ = rand.Read(b[:])
	return hex.EncodeToString(b[:])
}

func (e *Executor) initOutbox() error {
	return e.loadOutbox()
}

func (e *Executor) loadOutbox() error {
	e.eventMu.Lock()
	defer e.eventMu.Unlock()

	epoch, _, err := e.db.GetOutboxState()
	if err != nil {
		return err
	}
	if epoch != "" {
		e.epoch = epoch
	} else {
		e.epoch = generateEpoch()
		if err := e.db.SetOutboxEpoch(e.epoch); err != nil {
			return fmt.Errorf("set outbox epoch: %w", err)
		}
	}

	rows, err := e.db.ListOutboxRows()
	if err != nil {
		return fmt.Errorf("list outbox rows: %w", err)
	}

	e.terminalSeqnos = make(map[string]uint64)
	for _, r := range rows {
		e.outboxBytes += r.ByteSize
		entry, err := decodeEvent(r.Payload, r.Seqno)
		if err == nil && entry.GetAttemptResult() != nil {
			e.terminalSeqnos[entry.GetLeaseId()] = r.Seqno
		}
	}
	if e.outboxBytes > 0 {
		e.outboxIdleCh = make(chan struct{})
	}
	return nil
}

func (e *Executor) appendAndSend(leaseID string, payload any, control bool) error {
	entry := &millv1.Event{LeaseId: leaseID}
	switch payload := payload.(type) {
	case *millv1.Event_StatusEvent:
		entry.Payload = payload
	case *millv1.Event_AttemptResult:
		entry.Payload = payload
	case *millv1.Event_AttemptOutcome:
		entry.Payload = payload
	case *millv1.Event_CacheUpdate:
		entry.Payload = payload
	default:
		return fmt.Errorf("unsupported stream payload %T", payload)
	}
	durable := false
	isTerminal := false
	switch payload.(type) {
	case *millv1.Event_AttemptResult:
		durable = true
		isTerminal = true
	case *millv1.Event_AttemptOutcome, *millv1.Event_CacheUpdate:
		durable = true
	}
	entry.Seqno = ^uint64(0)
	wireSize := proto.Size(&millproto.Message{EventBatch: &millv1.EventBatch{
		Epoch:  e.epoch,
		Events: []*millv1.Event{entry},
	}})
	entry.Seqno = 0
	if wireSize > maxBatchBytes {
		return fmt.Errorf("control stream entry exceeds wire limit: %d > %d", wireSize, maxBatchBytes)
	}

	encoded, err := proto.Marshal(entry)
	if err != nil {
		return fmt.Errorf("marshal stream entry: %w", err)
	}

	e.eventMu.Lock()
	if _, terminal := e.terminalSeqnos[leaseID]; terminal {
		e.l.Warn("dropping stream entry after terminal", "lease", leaseID)
		e.eventMu.Unlock()
		return nil
	}
	if control && !durable && e.maxOutboxBytes > 0 && e.outboxBytes+int64(len(encoded)) > e.maxOutboxBytes {
		e.l.Warn("outbox reserve exhausted; dropping nonterminal status", "cap", e.maxOutboxBytes)
		e.eventMu.Unlock()
		return nil
	}
	seqno, err := e.db.AppendOutboxRow(encoded, control)
	if err != nil {
		e.eventMu.Unlock()
		return fmt.Errorf("append outbox row: %w", err)
	}
	if isTerminal {
		e.terminalSeqnos[leaseID] = seqno
	}
	if e.outboxBytes == 0 {
		e.outboxIdleCh = make(chan struct{})
	}
	e.outboxBytes += int64(len(encoded))
	e.eventMu.Unlock()

	e.sendPending()
	return nil
}

func (e *Executor) appendStatus(leaseID string, st *db.StatusRow) error {
	if st.Status != string(models.StatusKindRunning) {
		return fmt.Errorf("unsupported nonterminal status %q", st.Status)
	}
	exit, errStr := parseStatusExitAndError(st)
	payload := &millv1.Event_StatusEvent{StatusEvent: &millv1.StatusEvent{
		Status:   millv1.NonterminalStatus_NONTERMINAL_STATUS_RUNNING,
		Error:    errStr,
		ExitCode: exit,
	}}
	return e.appendAndSend(leaseID, payload, true)
}

func (e *Executor) appendCacheUpdate(leaseID string, update engine.CacheUpdate) error {
	var action millv1.CacheUpdateAction
	switch update.Action {
	case engine.CacheUsed:
		action = millv1.CacheUpdateAction_CACHE_UPDATE_ACTION_USED
	case engine.CacheStored:
		action = millv1.CacheUpdateAction_CACHE_UPDATE_ACTION_STORED
	case engine.CacheDiscarded:
		action = millv1.CacheUpdateAction_CACHE_UPDATE_ACTION_DISCARDED
	case engine.CacheMissing:
		action = millv1.CacheUpdateAction_CACHE_UPDATE_ACTION_MISSING
	default:
		return fmt.Errorf("unsupported cache update action %d", update.Action)
	}
	payload := &millv1.Event_CacheUpdate{CacheUpdate: &millv1.CacheUpdate{
		Action:    action,
		Id:        update.ID,
		SizeBytes: update.SizeBytes,
		Checksum:  update.Checksum,
	}}
	return e.appendAndSend(leaseID, payload, true)
}

func (e *Executor) appendTerminal(leaseID, status string, st *db.StatusRow) error {
	failureClass, failureReason := defaultTerminalAttribution(status)
	return e.appendTerminalWithArtifact(leaseID, status, st, "", "", failureClass, failureReason, true)
}

func defaultTerminalAttribution(status string) (string, string) {
	switch status {
	case string(models.StatusKindSuccess):
		return string(engine.FailureClassNone), string(engine.FailureReasonSuccess)
	case string(models.StatusKindTimeout):
		return string(engine.FailureClassUser), string(engine.FailureReasonTimeout)
	case string(models.StatusKindCancelled):
		return string(engine.FailureClassUser), string(engine.FailureReasonCancelled)
	default:
		return string(engine.FailureClassInfrastructure), string(engine.FailureReasonRuntimeFailed)
	}
}

func terminalStatusProto(status string) (millv1.TerminalStatus, error) {
	switch status {
	case string(models.StatusKindSuccess):
		return millv1.TerminalStatus_TERMINAL_STATUS_SUCCESS, nil
	case string(models.StatusKindFailed):
		return millv1.TerminalStatus_TERMINAL_STATUS_FAILED, nil
	case string(models.StatusKindTimeout):
		return millv1.TerminalStatus_TERMINAL_STATUS_TIMEOUT, nil
	case string(models.StatusKindCancelled):
		return millv1.TerminalStatus_TERMINAL_STATUS_CANCELLED, nil
	default:
		return 0, fmt.Errorf("unsupported terminal status %q", status)
	}
}

func (e *Executor) appendOutcome(leaseID, status string, st *db.StatusRow) error {
	terminalStatus, err := terminalStatusProto(status)
	if err != nil {
		return err
	}
	exit, errStr := parseStatusExitAndError(st)
	payload := &millv1.Event_AttemptOutcome{AttemptOutcome: &millv1.AttemptOutcome{
		Status:   terminalStatus,
		Error:    errStr,
		ExitCode: exit,
	}}
	return e.appendAndSend(leaseID, payload, true)
}

func (e *Executor) appendTerminalWithArtifact(
	leaseID, status string,
	st *db.StatusRow,
	ref, hash, failureClass, failureReason string,
	millRecordsTerminalMetrics bool,
) error {
	terminalStatus, err := terminalStatusProto(status)
	if err != nil {
		return err
	}

	exit, errStr := parseStatusExitAndError(st)
	var logArtifact *millv1.LogArtifact
	if ref != "" {
		logArtifact = &millv1.LogArtifact{
			Ref:  ref,
			Hash: hash,
		}
	}
	payload := &millv1.Event_AttemptResult{AttemptResult: &millv1.AttemptResult{
		Status:                     terminalStatus,
		Error:                      errStr,
		ExitCode:                   exit,
		LogArtifact:                logArtifact,
		FailureClass:               failureClass,
		FailureReason:              failureReason,
		MillRecordsTerminalMetrics: millRecordsTerminalMetrics,
	}}
	return e.appendAndSend(leaseID, payload, true)
}

func (e *Executor) recoverPendingArtifacts(parent context.Context) error {
	if e.db == nil {
		return nil
	}
	pending, err := e.db.ListPendingArtifacts()
	if err != nil || len(pending) == 0 {
		return err
	}
	ctx, cancel := context.WithTimeout(parent, 2*time.Minute)
	defer cancel()
	for _, p := range pending {
		if p.Ref != "" {
			if p.RepoDID == "" || p.Ref != models.LogArtifactRef(p.RepoDID, p.LeaseID) {
				continue
			}
			if e.writer == nil || e.authorizeArchive(ctx, p.LeaseID, true) != nil {
				continue
			}
			var logDir string
			if e.cfg != nil {
				logDir = e.cfg.Server.LogDir
			}
			wid := models.WorkflowId{
				PipelineId: models.PipelineId(p.PipelineID),
				Name:       p.Workflow,
			}
			logPath := models.LogFilePath(logDir, p.RepoDID, wid)
			f, openErr := os.Open(logPath)
			if openErr != nil {
				continue
			}
			uploadErr := e.writer.Put(ctx, p.Ref, f)
			_ = f.Close()
			if uploadErr != nil {
				continue
			}
		}

		st := &db.StatusRow{
			Status:   p.Status,
			Error:    &p.Error,
			ExitCode: &p.ExitCode,
		}
		if err := e.appendTerminalWithArtifact(
			p.LeaseID, p.Status, st, p.Ref, p.Hash, p.FailureClass, p.FailureReason,
			p.MillRecordsTerminalMetrics,
		); err == nil {
			_ = e.db.RemovePendingArtifact(p.LeaseID)
		}
	}
	return nil
}

func truncateEventString(value string) string {
	if len(value) > 65536 {
		return value[:65536]
	}
	return value
}

func (e *Executor) sendPending() {
	e.connMu.Lock()
	enc := e.enc
	e.connMu.Unlock()

	if enc == nil {
		return
	}

	e.flushMu.Lock()
	defer e.flushMu.Unlock()

	if err := e.sendPendingLocked(enc); err != nil {
		e.l.Error("send pending events failed", "err", err)
	}
}

func (e *Executor) sendPendingLocked(enc messageEncoder) error {
	for {
		rows, err := e.db.ListOutboxRowsAfter(e.sentSeqno, maxBatchEvents)
		if err != nil {
			return fmt.Errorf("list outbox rows after %d: %w", e.sentSeqno, err)
		}
		if len(rows) == 0 {
			return nil
		}
		if err := e.sendRows(enc, rows); err != nil {
			return err
		}
	}
}

func (e *Executor) sendRows(enc messageEncoder, rows []db.OutboxRow) error {
	events := make([]*millv1.Event, 0, len(rows))
	var lastSeqno uint64

	for _, r := range rows {
		ev, err := decodeEvent(r.Payload, r.Seqno)
		if err != nil {
			return fmt.Errorf("decode event at seqno %d: %w", r.Seqno, err)
		}
		events = append(events, ev)
		lastSeqno = r.Seqno
	}

	batch := &millv1.EventBatch{
		Epoch:  e.epoch,
		Events: events,
	}

	e.sendMu.Lock()
	defer e.sendMu.Unlock()

	if err := enc.Encode(&millproto.Message{EventBatch: batch}); err != nil {
		return fmt.Errorf("encode event batch (seqno %d..%d): %w", rows[0].Seqno, lastSeqno, err)
	}
	e.sentSeqno = lastSeqno
	return nil
}

func (e *Executor) replay(ackSeqno uint64) error {
	e.connMu.Lock()
	enc := e.enc
	e.connMu.Unlock()
	if enc == nil {
		return nil
	}

	e.flushMu.Lock()
	defer e.flushMu.Unlock()

	if ackSeqno > 0 {
		if err := e.deleteOutboxPrefix(ackSeqno); err != nil {
			return fmt.Errorf("delete resumed outbox prefix through %d: %w", ackSeqno, err)
		}
	}
	e.sendMu.Lock()
	e.sentSeqno = ackSeqno
	e.sendMu.Unlock()

	return e.sendPendingLocked(enc)
}

func (e *Executor) handleAck(ack *millv1.Ack) {
	if ack == nil || ack.GetEpoch() != e.epoch {
		return
	}

	upTo := ack.GetUpToSeqno()
	if upTo == 0 {
		return
	}

	if err := e.deleteOutboxPrefix(upTo); err != nil {
		e.l.Error("delete outbox prefix failed", "upTo", upTo, "err", err)
	}
}

func (e *Executor) subtractOutboxBytes(deleted db.OutboxDeletion) {
	e.outboxBytes = max(0, e.outboxBytes-deleted.Bytes)
}

func (e *Executor) deleteOutboxPrefix(upTo uint64) error {
	e.eventMu.Lock()
	defer e.eventMu.Unlock()

	deleted, err := e.db.DeleteOutboxPrefix(upTo)
	if err == nil {
		e.subtractOutboxBytes(deleted)
		for leaseID, seqno := range e.terminalSeqnos {
			if seqno <= upTo {
				delete(e.terminalSeqnos, leaseID)
			}
		}
		if e.outboxBytes == 0 && e.outboxIdleCh != nil {
			close(e.outboxIdleCh)
			e.outboxIdleCh = nil
		}
	}
	return err
}

func (e *Executor) outboxIdle() <-chan struct{} {
	e.eventMu.Lock()
	defer e.eventMu.Unlock()

	if e.outboxBytes > 0 {
		if e.outboxIdleCh == nil {
			e.outboxIdleCh = make(chan struct{})
		}
		return e.outboxIdleCh
	}

	idle := make(chan struct{})
	close(idle)
	return idle
}

func parseStatusExitAndError(st *db.StatusRow) (int64, string) {
	if st == nil {
		return 0, ""
	}
	var exit int64
	if st.ExitCode != nil {
		exit = *st.ExitCode
	}
	var errStr string
	if st.Error != nil {
		errStr = truncateEventString(*st.Error)
	}
	return exit, errStr
}

func decodeEvent(payload []byte, seqno uint64) (*millv1.Event, error) {
	var ev millv1.Event
	if err := proto.Unmarshal(payload, &ev); err != nil {
		return nil, err
	}
	ev.Seqno = seqno
	return &ev, nil
}
