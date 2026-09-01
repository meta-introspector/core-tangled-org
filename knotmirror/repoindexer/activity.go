package repoindexer

import (
	"bufio"
	"bytes"
	"context"
	"database/sql"
	"errors"
	"fmt"
	"io"
	"log/slog"
	"os/exec"
	"path/filepath"
	"regexp"
	"strings"
	"time"

	"github.com/bluesky-social/indigo/atproto/syntax"
	"tangled.org/core/knotmirror/db"
	"tangled.org/core/log"
)

const (
	commitActivityPollInterval = time.Minute
	commitActivityBatchPause   = 100 * time.Millisecond
	commitActivityBatchSize    = 500
	commitActivityMonths       = 24
)

var (
	commitObjectIDPattern = regexp.MustCompile(`^[0-9a-f]{40}([0-9a-f]{24})?$`)
	errCommitWalk         = errors.New("commit walk failed")
)

type CommitActivityScheduler struct {
	logger   *slog.Logger
	db       *sql.DB
	repoBase string
	wake     chan struct{}
}

func NewCommitActivityScheduler(l *slog.Logger, database *sql.DB, repoBase string) *CommitActivityScheduler {
	return &CommitActivityScheduler{
		logger:   log.SubLogger(l, "commit-activity"),
		db:       database,
		repoBase: repoBase,
		wake:     make(chan struct{}, 1),
	}
}

func (s *CommitActivityScheduler) Start(ctx context.Context) error {
	if err := db.ResetAbandonedCommitActivityJobs(ctx, s.db); err != nil {
		return err
	}
	go s.run(ctx)
	return nil
}

func (s *CommitActivityScheduler) Enqueue(ctx context.Context, repoDid syntax.DID) error {
	if err := db.EnqueueCommitActivity(ctx, s.db, repoDid.String()); err != nil {
		return err
	}
	select {
	case s.wake <- struct{}{}:
	default:
	}
	return nil
}

func (s *CommitActivityScheduler) run(ctx context.Context) {
	nextPrune := time.Now().Add(5 * time.Minute)
	for {
		s.drain(ctx)
		if ctx.Err() == nil && !time.Now().Before(nextPrune) {
			before := monthStart(time.Now().UTC()).AddDate(0, -commitActivityMonths, 0)
			if err := db.PruneCommitActivity(ctx, s.db, before); err != nil {
				s.logger.Warn("pruning commit activity failed", "err", err)
				nextPrune = time.Now().Add(commitActivityPollInterval)
			} else {
				nextPrune = time.Now().Add(24 * time.Hour)
			}
		}
		timer := time.NewTimer(commitActivityPollInterval)
		select {
		case <-ctx.Done():
			timer.Stop()
			return
		case <-s.wake:
			timer.Stop()
		case <-timer.C:
		}
	}
}

func (s *CommitActivityScheduler) drain(ctx context.Context) {
	for ctx.Err() == nil {
		job, err := db.ClaimCommitActivityJob(ctx, s.db)
		if err != nil {
			s.logger.Error("claiming commit activity failed", "err", err)
			return
		}
		if job == nil {
			return
		}

		start := time.Now()
		refs, inserted, err := s.index(ctx, *job)
		if err == nil {
			err = db.CompleteCommitActivityJob(ctx, s.db, *job, refs)
		}
		if err != nil {
			retryAt := time.Now().Add(commitActivityBackoff(job.RetryCount))
			if retryErr := db.RetryCommitActivityJob(ctx, s.db, *job, retryAt, err); retryErr != nil {
				s.logger.Error("retrying commit activity failed", "repo", job.RepoDid, "err", retryErr)
				return
			}
			s.logger.Warn("commit activity indexing deferred", "repo", job.RepoDid, "retry_at", retryAt, "err", err)
		} else {
			s.logger.Debug("indexed commit activity", "repo", job.RepoDid, "commits", inserted, "duration", time.Since(start))
		}
	}
}

func (s *CommitActivityScheduler) index(ctx context.Context, job db.CommitActivityJob) ([]db.CommitRef, int64, error) {
	repoDid, err := syntax.ParseDID(job.RepoDid)
	if err != nil {
		return nil, 0, fmt.Errorf("invalid repo DID: %w", err)
	}
	repoPath := filepath.Join(s.repoBase, repoDid.String())
	refs, err := currentBranchRefs(ctx, repoPath)
	if err != nil {
		return nil, 0, err
	}
	previous, err := db.GetCommitActivityRefs(ctx, s.db, repoDid.String())
	if err != nil {
		return nil, 0, err
	}
	currentMonth := monthStart(time.Now().UTC())
	cutoff := currentMonth.AddDate(0, -(commitActivityMonths - 1), 0)
	before := currentMonth.AddDate(0, 1, 0)

	inserted, err := scanCommitActivity(ctx, repoPath, refs, previous, cutoff, before, func(batch []db.CommitActivity) (int64, error) {
		count, err := db.SaveCommitActivityBatch(ctx, s.db, batch)
		if err != nil {
			return 0, err
		}
		timer := time.NewTimer(commitActivityBatchPause)
		select {
		case <-ctx.Done():
			timer.Stop()
			return 0, ctx.Err()
		case <-timer.C:
		}
		return count, nil
	})
	return refs, inserted, err
}

func commitActivityBackoff(retryCount int) time.Duration {
	retryCount = min(max(retryCount, 0), 10)
	return min(time.Second*time.Duration(1<<retryCount), time.Hour)
}

func currentBranchRefs(ctx context.Context, repoPath string) ([]db.CommitRef, error) {
	out, err := runLowestPriorityGit(ctx, repoPath, "for-each-ref", "--format=%(refname)%00%(objectname)", "refs/heads")
	if err != nil {
		return nil, fmt.Errorf("listing branch refs: %w", err)
	}
	refs := make([]db.CommitRef, 0)
	for line := range strings.SplitSeq(string(out), "\n") {
		name, oid, ok := strings.Cut(line, "\x00")
		if !ok || !strings.HasPrefix(name, "refs/heads/") || !commitObjectIDPattern.MatchString(oid) {
			continue
		}
		refs = append(refs, db.CommitRef{Name: name, OID: oid})
	}
	return refs, nil
}

type saveCommitBatch func([]db.CommitActivity) (int64, error)

func scanCommitActivity(
	ctx context.Context,
	repoPath string,
	refs []db.CommitRef,
	previous []db.CommitRef,
	cutoff time.Time,
	before time.Time,
	save saveCommitBatch,
) (int64, error) {
	if len(refs) == 0 {
		return 0, nil
	}
	inserted, err := scanCommitActivityOnce(ctx, repoPath, refs, previous, cutoff, before, save)
	if err == nil || len(previous) == 0 || !errors.Is(err, errCommitWalk) {
		return inserted, err
	}
	fallback, fallbackErr := scanCommitActivityOnce(ctx, repoPath, refs, nil, cutoff, before, save)
	return inserted + fallback, fallbackErr
}

func scanCommitActivityOnce(
	ctx context.Context,
	repoPath string,
	refs []db.CommitRef,
	previous []db.CommitRef,
	cutoff time.Time,
	before time.Time,
	save saveCommitBatch,
) (int64, error) {
	args := []string{
		"log",
		"--format=format:%H%x00%ce%x00%cI%x00",
		"--since-as-filter=" + cutoff.Format(time.RFC3339),
	}
	seenTips := make(map[string]struct{})
	for _, ref := range refs {
		if _, ok := seenTips[ref.OID]; ok {
			continue
		}
		seenTips[ref.OID] = struct{}{}
		args = append(args, ref.OID)
	}
	if len(previous) > 0 {
		args = append(args, "--not")
		for _, ref := range previous {
			if commitObjectIDPattern.MatchString(ref.OID) {
				args = append(args, ref.OID)
			}
		}
	}
	args = append(args, "--")

	cmd := lowestPriorityGitCommand(ctx, repoPath, args...)
	stdout, err := cmd.StdoutPipe()
	if err != nil {
		return 0, fmt.Errorf("opening git log output: %w", err)
	}
	var stderr bytes.Buffer
	cmd.Stderr = &stderr
	if err := cmd.Start(); err != nil {
		return 0, fmt.Errorf("starting git log: %w", err)
	}
	waited := false
	defer func() {
		if !waited {
			_ = cmd.Process.Kill()
			_ = cmd.Wait()
		}
	}()

	reader := bufio.NewReaderSize(stdout, 64*1024)
	batch := make([]db.CommitActivity, 0, commitActivityBatchSize)
	var inserted int64
	for {
		oid, err := readNullField(reader)
		if errors.Is(err, io.EOF) && oid == "" {
			break
		}
		if err != nil {
			return inserted, fmt.Errorf("reading commit oid: %w", err)
		}
		email, err := readNullField(reader)
		if err != nil {
			return inserted, fmt.Errorf("reading commit email: %w", err)
		}
		committed, err := readNullField(reader)
		if err != nil {
			return inserted, fmt.Errorf("reading commit time: %w", err)
		}

		oid = strings.TrimSpace(oid)
		identity := normalizeCommitter(email)
		at, parseErr := time.Parse(time.RFC3339, strings.TrimSpace(committed))
		if !commitObjectIDPattern.MatchString(oid) || identity == "" || len(identity) > 2_048 || parseErr != nil {
			continue
		}
		at = at.UTC()
		if at.Before(cutoff) || !at.Before(before) {
			continue
		}
		batch = append(batch, db.CommitActivity{
			OID:       oid,
			Committer: identity,
			Month:     monthStart(at).Format(time.DateOnly),
		})
		if len(batch) == cap(batch) {
			count, saveErr := save(batch)
			if saveErr != nil {
				return inserted, saveErr
			}
			inserted += count
			batch = batch[:0]
		}
	}
	waitErr := cmd.Wait()
	waited = true
	if waitErr != nil {
		return inserted, fmt.Errorf("%w: %v: %s", errCommitWalk, waitErr, strings.TrimSpace(stderr.String()))
	}
	if len(batch) > 0 {
		count, err := save(batch)
		if err != nil {
			return inserted, err
		}
		inserted += count
	}
	return inserted, nil
}

func readNullField(r *bufio.Reader) (string, error) {
	field, err := r.ReadString(0)
	return strings.TrimSuffix(field, "\x00"), err
}

func normalizeCommitter(value string) string {
	value = strings.TrimSpace(value)
	if did, err := syntax.ParseDID(value); err == nil {
		return did.String()
	}
	return strings.ToLower(value)
}

func monthStart(value time.Time) time.Time {
	value = value.UTC()
	return time.Date(value.Year(), value.Month(), 1, 0, 0, 0, 0, time.UTC)
}

func lowestPriorityGitCommand(ctx context.Context, repoPath string, args ...string) *exec.Cmd {
	gitArgs := append([]string{"-C", repoPath}, args...)
	if _, err := exec.LookPath("ionice"); err == nil {
		return exec.CommandContext(ctx, "ionice", append([]string{"-c", "3", "nice", "-n", "19", "git"}, gitArgs...)...)
	}
	return exec.CommandContext(ctx, "nice", append([]string{"-n", "19", "git"}, gitArgs...)...)
}

func runLowestPriorityGit(ctx context.Context, repoPath string, args ...string) ([]byte, error) {
	cmd := lowestPriorityGitCommand(ctx, repoPath, args...)
	out, err := cmd.CombinedOutput()
	if err != nil {
		return nil, fmt.Errorf("%s: %w", strings.TrimSpace(string(out)), err)
	}
	return out, nil
}
