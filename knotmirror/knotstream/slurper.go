package knotstream

import (
	"context"
	"database/sql"
	"fmt"
	"log/slog"
	"sync"
	"time"

	"github.com/bluesky-social/indigo/atproto/syntax"
	"github.com/gorilla/websocket"
	"tangled.org/core/knotfeed"
	"tangled.org/core/knotmirror/config"
	"tangled.org/core/knotmirror/db"
	"tangled.org/core/knotmirror/models"
	"tangled.org/core/log"
	"tangled.org/core/netutil"
)

const maxConnectFailures = 30

type KnotSlurper struct {
	logger *slog.Logger
	db     *sql.DB
	cfg    config.SlurperConfig
	ssrf   bool

	subsLk sync.Mutex
	subs   map[string]*subscription
}

const (
	markAttempts   = 3
	markRetryDelay = 100 * time.Millisecond
)

func NewKnotSlurper(l *slog.Logger, db *sql.DB, cfg *config.Config) *KnotSlurper {
	return &KnotSlurper{
		logger: log.SubLogger(l, "slurper"),
		db:     db,
		cfg:    cfg.Slurper,
		ssrf:   cfg.KnotSSRF,
		subs:   make(map[string]*subscription),
	}
}

func (s *KnotSlurper) Run(ctx context.Context) {
	for {
		select {
		case <-ctx.Done():
			return
		case <-time.After(s.cfg.PersistCursorPeriod):
			if err := s.persistCursors(ctx); err != nil {
				s.logger.Error("failed to flush cursors", "err", err)
			}
		}
	}
}

func (s *KnotSlurper) CheckIfSubscribed(hostname string) bool {
	s.subsLk.Lock()
	defer s.subsLk.Unlock()

	_, ok := s.subs[hostname]
	return ok
}

func (s *KnotSlurper) Shutdown(ctx context.Context) error {
	s.subsLk.Lock()
	subs := make([]*subscription, 0, len(s.subs))
	for _, sub := range s.subs {
		subs = append(subs, sub)
	}
	s.subsLk.Unlock()

	for _, sub := range subs {
		sub.scheduler.Drain(ctx)
	}

	s.logger.Info("starting shutdown host cursor flush")
	err := s.persistCursors(ctx)
	if err != nil {
		s.logger.Error("shutdown error", "err", err)
	}
	s.logger.Info("slurper shutdown complete")
	return err
}

func (s *KnotSlurper) persistCursors(ctx context.Context) error {
	s.subsLk.Lock()
	cursors := make([]models.HostCursor, len(s.subs))
	i := 0
	for _, sub := range s.subs {
		cursors[i] = sub.HostCursor()
		i++
	}
	s.subsLk.Unlock()

	if len(cursors) == 0 {
		return nil
	}
	return db.StoreCursors(ctx, s.db, cursors)
}

func (s *KnotSlurper) Subscribe(host models.Host) error {
	s.subsLk.Lock()
	defer s.subsLk.Unlock()

	_, ok := s.subs[host.Hostname]
	if ok {
		return fmt.Errorf("already subscribed: %s", host.Hostname)
	}

	sub := &subscription{
		hostname: host.Hostname,
	}
	do := func(ctx context.Context, task *Task) error {
		err := s.ProcessEvent(ctx, task)
		if err == nil {
			sub.MarkApplied(task.seq)
		}
		return err
	}
	sub.scheduler = NewParallelScheduler(
		s.cfg.ConcurrencyPerHost,
		do,
	)
	sub.lastSeq.Store(host.LastSeq)
	sub.appliedSeq.Store(host.LastSeq)
	s.subs[host.Hostname] = sub

	ctx := context.TODO()

	sub.scheduler.Start(ctx)
	go s.runConsumer(ctx, host, sub)
	return nil
}

func (s *KnotSlurper) dialer(host models.Host) *websocket.Dialer {
	if !host.NoSSL || s.ssrf {
		d := netutil.SSRFWebsocketDialer(false)
		d.HandshakeTimeout = 5 * time.Second
		return d
	}
	return &websocket.Dialer{HandshakeTimeout: 5 * time.Second}
}

func (s *KnotSlurper) runConsumer(ctx context.Context, host models.Host, sub *subscription) {
	l := s.logger.With("host", host.Hostname)
	defer func() {
		s.subsLk.Lock()
		defer s.subsLk.Unlock()

		l.Info("unsubscribing knot")
		delete(s.subs, host.Hostname)
	}()

	ctx, cancel := context.WithCancel(ctx)
	defer cancel()

	connectedInbound.Inc()
	defer connectedInbound.Dec()

	highWater := sub.LastSeq()
	connectFailures := 0

	consumer := &knotfeed.Consumer{
		Host:   host.Hostname,
		NoTLS:  host.NoSSL,
		Dialer: s.dialer(host),
		Logger: l,
		LoadCursor: func(context.Context) (int64, error) {
			return sub.AppliedSeq(), nil
		},
		StoreCursor: func(_ context.Context, seq int64) error {
			sub.lastSeq.Store(seq)
			return nil
		},
		Handle: func(ctx context.Context, msg knotfeed.Message) error {
			if msg.Type != knotfeed.TypeCommit || msg.Commit == nil {
				return nil
			}
			ops := 0
			var first knotfeed.RecordOp
			for _, op := range msg.Commit.Records {
				if op.Collection != knotfeed.GitRefCollection {
					continue
				}
				ops++
				if ops == 1 {
					first = op
				}
			}
			if ops == 0 {
				return nil
			}
			firehoseRefOpsReceived.Add(float64(ops))
			sub.scheduler.AddTask(ctx, &Task{
				Key:     msg.Commit.Repo,
				repoDid: msg.Commit.Repo,
				seq:     msg.Commit.Seq,
				op:      first,
			})
			return nil
		},
		OutdatedReplay: func(ctx context.Context) int64 {
			if _, err := s.desynchronizeHostRepos(ctx, host); err != nil {
				l.Warn("couldn't mark repos desynchronized, retrying on the next outdated notice")
				return sub.LastSeq()
			}
			return 0
		},
		OnConnectError: func(connectErr error) {
			if seq := sub.LastSeq(); seq > highWater {
				highWater = seq
				connectFailures = 0
			}
			connectFailures++
			l.Warn("dialing failed", "err", connectErr, "failures", connectFailures)
			if connectFailures <= maxConnectFailures {
				return
			}
			l.Warn("host doesn't appear to be online, disabling for now")
			host.Status = models.HostStatusOffline
			host.LastSeq = sub.AppliedSeq()
			if err := db.UpsertHost(ctx, s.db, &host); err != nil {
				l.Error("failed to update host status", "err", err)
			}
			cancel()
		},
	}
	if err := consumer.Run(ctx); err != nil {
		l.Error("firehose consumer stopped", "err", err)
	}
}

func (s *KnotSlurper) desynchronizeHostRepos(ctx context.Context, host models.Host) (int64, error) {
	n, err := db.DesynchronizeReposByKnotHost(ctx, s.db, &host)
	if err != nil {
		s.logger.With("host", host.Hostname).Error("failed to mark repos desynchronized", "err", err)
		return 0, err
	}
	s.logger.With("host", host.Hostname).Warn("firehose cursor outdated, marked repos desynchronized", "repos", n)
	return n, nil
}

func (s *KnotSlurper) ProcessEvent(ctx context.Context, task *Task) error {
	l := s.logger.With("src", task.Key, "repo", task.repoDid)

	if task.repoDid == "" {
		l.Warn("skipping ref op: commit frame has no repo did")
		firehoseRefOpsSkipped.Inc()
		return nil
	}
	repoDid, err := syntax.ParseDID(task.repoDid)
	if err != nil {
		l.Warn("skipping ref op: commit frame has invalid repo did", "err", err)
		firehoseRefOpsSkipped.Inc()
		return nil
	}

	curr, err := db.GetRepoByRepoDid(ctx, s.db, repoDid)
	if err != nil {
		return fmt.Errorf("failed to get repo '%s': %w", task.repoDid, err)
	}
	if curr == nil {
		l.Warn("skipping event from unknown repo", "key", task.repoDid)
		firehoseRefOpsSkipped.Inc()
		return nil
	}
	l = l.With("repoAt", curr.AtUri())

	if curr.State != models.RepoStateActive {
		l.Debug("skipping non-active repo")
		firehoseRefOpsSkipped.Inc()
		return nil
	}

	var markErr error
	for attempt := range markAttempts {
		if attempt > 0 {
			select {
			case <-ctx.Done():
				return ctx.Err()
			case <-time.After(markRetryDelay << attempt):
			}
		}
		markErr = db.UpdateRepoState(ctx, s.db, curr.RepoDid, models.RepoStateDesynchronized)
		if markErr == nil {
			break
		}
	}
	if markErr != nil {
		return fmt.Errorf("marking %s desynchronized: %w", curr.RepoDid, markErr)
	}

	l.Info("event processed", "action", task.op.Action, "rkey", task.op.Rkey)

	firehoseRefOpsProcessed.Inc()
	return nil
}
