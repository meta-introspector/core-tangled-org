package executor

import (
	"context"
	"crypto/sha256"
	"encoding/hex"
	"errors"
	"fmt"
	"io"
	"os"
	"path/filepath"
	"sync"
	"time"

	"github.com/hpcloud/tail"
	"tangled.org/core/spindle/db"
	"tangled.org/core/spindle/engine"
	millproto "tangled.org/core/spindle/mill/proto"
	millv1 "tangled.org/core/spindle/mill/proto/gen"
	"tangled.org/core/spindle/models"
	"tangled.org/core/spindle/secrets"
)

func (e *Executor) observeLoop(ctx context.Context, sub <-chan struct{}, cursor int64) {
	ticker := time.NewTicker(5 * time.Second)
	defer ticker.Stop()

	for {
		select {
		case <-ctx.Done():
			return
		case <-sub:
		case <-ticker.C:
		}
		e.drainEvents(&cursor)
	}
}

func (e *Executor) drainEvents(cursor *int64) {
	events, err := e.db.GetEvents(*cursor, 128)
	if err != nil {
		e.l.Error("drain status events failed", "err", err)
		return
	}
	for _, event := range events {
		if event.Id > *cursor {
			*cursor = event.Id
		}
		if err := e.onStatusRow(&event); err != nil {
			e.l.Error("process status row failed", "err", err)
		}
	}
}

func (e *Executor) onStatusRow(st *db.StatusRow) error {
	res := e.reservationFor(st.Pipeline, st.Workflow)
	if res == nil {
		return nil
	}

	if models.StatusKind(st.Status).IsFinish() {
		reported, err := e.reportOutcome(res, st)
		if err != nil {
			e.l.Error("report outcome failed", "lease", res.leaseID, "err", err)
		}
		if !reported {
			return e.finishJob(res, st)
		}
		// a debug shell can hold the VM for minutes, and waiting here stalls every other job's status
		e.finishWG.Add(1)
		go func() {
			defer e.finishWG.Done()
			if err := e.finishJob(res, st); err != nil {
				e.l.Error("finish job failed", "lease", res.leaseID, "err", err)
			}
		}()
		return nil
	}

	return e.appendStatus(res.leaseID, st)
}

// false when the run already ended or the mill predates outcomes
func (e *Executor) reportOutcome(res *reservation, st *db.StatusRow) (bool, error) {
	e.mu.Lock()
	if e.active[res.leaseID] != res || !res.millAcceptsOutcome || res.runDone == nil {
		e.mu.Unlock()
		return false, nil
	}
	select {
	case <-res.runDone:
		e.mu.Unlock()
		return false, nil
	default:
	}
	status := st.Status
	if res.cancelled {
		status = string(models.StatusKindCancelled)
	}
	res.reportedStatus = status
	e.mu.Unlock()

	// every log line has to reach the mill before the status does
	if res.stopTail != nil {
		res.stopTail()
	}
	return true, e.appendOutcome(res.leaseID, status, st)
}

func (e *Executor) finishJob(res *reservation, st *db.StatusRow) error {
	e.mu.Lock()
	if e.active[res.leaseID] != res {
		e.mu.Unlock()
		return nil
	}
	cancelled := res.cancelled
	reported := res.reportedStatus
	runDone := res.runDone
	e.mu.Unlock()

	if runDone != nil {
		<-runDone
	}
	e.mu.Lock()
	failureClass := res.failureClass
	failureReason := res.failureReason
	millRecordsTerminalMetrics := res.millRecordsTerminalMetrics
	e.mu.Unlock()

	// the log tail finalizes first so all log lines precede the terminal event
	if res.stopTail != nil {
		res.stopTail()
	}

	terminalStatus := st.Status
	if cancelled {
		terminalStatus = string(models.StatusKindCancelled)
	}
	if reported != "" {
		// the mill already published it, so a late cancel can't change it
		terminalStatus = reported
	}
	if cancelled && terminalStatus == string(models.StatusKindCancelled) {
		failureClass = string(engine.FailureClassUser)
		failureReason = string(engine.FailureReasonCancelled)
	}
	if failureClass == "" || failureReason == "" {
		failureClass, failureReason = defaultTerminalAttribution(terminalStatus)
	}
	var logDir string
	if e.cfg != nil {
		logDir = e.cfg.Server.LogDir
	}
	repoDID := res.pipeline.RepoDid.String()
	logPath := models.LogFilePath(logDir, repoDID, res.wid)

	var errStr string
	if st != nil && st.Error != nil {
		errStr = *st.Error
	}
	var exitCode int64
	if st != nil && st.ExitCode != nil {
		exitCode = *st.ExitCode
	}

	// sha256 of the log file
	hash := ""
	if f, err := os.Open(logPath); err == nil {
		h := sha256.New()
		if _, err := io.Copy(h, f); err == nil {
			hash = "sha256:" + hex.EncodeToString(h.Sum(nil))
		}
		_ = f.Close()
	}

	// refs are opaque keys interpreted by the configured artifact store
	ref := models.LogArtifactRef(repoDID, res.leaseID)

	// persist pending artifact state so a restart can retry the upload
	if e.db != nil && !res.authorizePrivateArchive {
		_ = e.db.SavePendingArtifact(
			res.leaseID, repoDID, res.wid, terminalStatus, errStr, exitCode, ref, hash,
			failureClass, failureReason, millRecordsTerminalMetrics,
		)
	}

	// upload with a context that survives job cancellation
	cleanupCtx, cancel := context.WithTimeout(context.WithoutCancel(context.Background()), 2*time.Minute)
	defer cancel()

	if e.writer != nil {
		if f, err := os.Open(logPath); err == nil {
			defer f.Close()
			if res.authorizePrivateArchive && e.authorizeArchive(cleanupCtx, res.leaseID, false) != nil {
				ref, hash = "", ""
			} else if uploadErr := e.writer.Put(cleanupCtx, ref, f); uploadErr != nil {
				e.l.Error("artifact upload failed", "lease", res.leaseID, "err", uploadErr)
				return fmt.Errorf("artifact upload: %w", uploadErr)
			}
		}
	}

	// append the terminal event with the LogArtifact ref
	if err := e.appendTerminalWithArtifact(
		res.leaseID, terminalStatus, st, ref, hash,
		failureClass, failureReason, millRecordsTerminalMetrics,
	); err != nil {
		return err
	}

	// only drop the pending state once the terminal event is in the outbox
	if e.db != nil {
		_ = e.db.RemovePendingArtifact(res.leaseID)
	}
	e.mu.Lock()
	cleanup := e.removeReservationLocked(res, false)
	e.mu.Unlock()

	cleanup()

	e.pushSnapshot()
	return nil
}

func (e *Executor) reservationFor(pipelineID, workflow string) *reservation {
	e.mu.Lock()
	defer e.mu.Unlock()
	for _, res := range e.active {
		if res.wid.PipelineId == models.PipelineId(pipelineID) && res.wid.Name == workflow {
			return res
		}
	}
	return nil
}

func (e *Executor) maskSecrets(res *reservation, text string) string {
	if res == nil || res.mask == nil {
		return text
	}
	return res.mask.Mask(text)
}

func (e *Executor) SendLiveLog(leaseID string, raw []byte) error {
	e.connMu.Lock()
	enc := e.enc
	e.connMu.Unlock()
	if enc == nil {
		return nil
	}
	return enc.Encode(&millproto.Message{
		LiveLog: &millv1.LiveLog{
			LeaseId: leaseID,
			RawJson: raw,
		},
	})
}

func (e *Executor) startTail(res *reservation) {
	path := models.LogFilePath(e.cfg.Server.LogDir, res.pipeline.RepoDid.String(), res.wid)
	if err := os.MkdirAll(filepath.Dir(path), 0o700); err != nil {
		e.l.Error("create log directory", "wid", res.wid, "err", err)
		return
	}
	t, err := tail.TailFile(path, tail.Config{
		Follow:    true,
		ReOpen:    true,
		MustExist: false,
		Location:  &tail.SeekInfo{Offset: 0, Whence: io.SeekStart},
		Logger:    tail.DiscardingLogger,
	})
	if err != nil {
		e.l.Error("tail log file failed", "wid", res.wid, "err", err)
		return
	}

	done := make(chan struct{})
	go func() {
		defer close(done)
		for line := range t.Lines {
			if line == nil || line.Err != nil {
				continue
			}
			masked := e.maskSecrets(res, line.Text)
			_ = e.SendLiveLog(res.leaseID, []byte(masked+"\n"))
		}
	}()

	var once sync.Once
	res.stopTail = func() {
		once.Do(func() {
			_ = t.StopAtEOF()
			<-done
		})
	}
}

type memVault struct {
	secrets []secrets.UnlockedSecret
}

// the live stream must hide exactly what the persisted log hides, so it goes
// through the same masker: encoded and line-split variants included
func newSecretMask(pb []*millv1.Secret) *models.SecretMask {
	values := make([]string, 0, len(pb))
	for _, s := range pb {
		values = append(values, s.Value)
	}
	return models.NewSecretMask(values)
}

func newMemVault(pb []*millv1.Secret) *memVault {
	v := &memVault{secrets: make([]secrets.UnlockedSecret, 0, len(pb))}
	for _, s := range pb {
		v.secrets = append(v.secrets, secrets.UnlockedSecret{
			Key:   s.Key,
			Value: s.Value,
		})
	}
	return v
}

func (v *memVault) GetSecretsUnlocked(ctx context.Context, repo secrets.RepoIdentifier) ([]secrets.UnlockedSecret, error) {
	return v.secrets, nil
}
func (v *memVault) GetSecretsLocked(ctx context.Context, repo secrets.RepoIdentifier) ([]secrets.LockedSecret, error) {
	return nil, nil
}
func (v *memVault) AddSecret(ctx context.Context, s secrets.UnlockedSecret) error { return nil }
func (v *memVault) RemoveSecret(ctx context.Context, s secrets.Secret[any]) error { return nil }
func (v *memVault) RemoveAllSecrets(ctx context.Context, repo secrets.RepoIdentifier) error {
	return nil
}

var _ secrets.Manager = (*memVault)(nil)

func (e *Executor) authorizeArchive(ctx context.Context, leaseID string, recovery bool) error {
	if e.archiveAuth == nil {
		return errors.New("archive authorization unavailable")
	}
	ctx, cancel := context.WithTimeout(ctx, 5*time.Second)
	defer cancel()
	_, err := e.archiveAuth.ask(ctx, func(id string) *millproto.Message {
		return &millproto.Message{AuthorizeArchiveReq: &millv1.AuthorizeArchiveRequest{RequestId: id, LeaseId: leaseID, Recovery: recovery}}
	})
	return err
}
