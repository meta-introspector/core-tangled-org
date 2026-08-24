package knotfeed

import (
	"cmp"
	"context"
	"errors"
	"fmt"
	"log/slog"
	"net/url"
	"time"

	"github.com/gorilla/websocket"
)

const (
	livenessTimeout  = 90 * time.Second
	pongWriteTimeout = 5 * time.Second
	initialBackoff   = time.Second
	maxBackoff       = 60 * time.Second
	maxFrameBytes    = 8 << 20
	subscribeReposNS = "com.atproto.sync.subscribeRepos"

	defaultMaxHandlerAttempts = 3
	defaultPoisonGrace        = 10 * time.Minute
)

type Consumer struct {
	Host   string
	NoTLS  bool
	Dialer *websocket.Dialer
	Logger *slog.Logger

	LoadCursor     func(context.Context) (int64, error)
	StoreCursor    func(context.Context, int64) error
	Handle         func(context.Context, Message) error
	OutdatedReplay func(context.Context) int64
	OnConnectError func(error)

	ReplayFromStart bool

	MaxHandlerAttempts int
	PoisonGrace        time.Duration

	now func() time.Time

	poisonSeq      int64
	poisonAttempts int
	poisonSince    time.Time
}

func (c *Consumer) Run(ctx context.Context) error {
	c.fill()
	logger := c.Logger
	backoff := initialBackoff
	for {
		if ctx.Err() != nil {
			return nil
		}
		advanced, resync, err := c.session(ctx)
		switch {
		case err != nil:
			if c.OnConnectError != nil && isConnectError(err) {
				c.OnConnectError(err)
			}
			logger.Error("firehose session failed", "host", c.Host, "err", err)
		case resync:
			advanced = true
		}
		if advanced {
			backoff = initialBackoff
		} else {
			backoff = min(backoff*2, maxBackoff)
		}
		if resync {
			continue
		}
		timer := time.NewTimer(backoff)
		select {
		case <-ctx.Done():
			timer.Stop()
			return nil
		case <-timer.C:
		}
	}
}

type connectError struct{ err error }

func (e connectError) Error() string { return e.err.Error() }

func (e connectError) Unwrap() error { return e.err }

func isConnectError(err error) bool {
	var ce connectError
	return errors.As(err, &ce)
}

func (c *Consumer) session(ctx context.Context) (advanced bool, resync bool, err error) {
	cursor, err := c.LoadCursor(ctx)
	if err != nil {
		return false, false, fmt.Errorf("loading cursor: %w", err)
	}
	conn, _, err := c.Dialer.DialContext(ctx, c.url(cursor), nil)
	if err != nil {
		return false, false, connectError{err}
	}
	defer conn.Close()
	watcher := context.AfterFunc(ctx, func() { conn.Close() })
	defer watcher()
	conn.SetReadLimit(maxFrameBytes)
	c.Logger.Info("subscribed to the firehose", "host", c.Host, "cursor", cursor)

	conn.SetPingHandler(func(payload string) error {
		conn.SetReadDeadline(time.Now().Add(livenessTimeout))
		return conn.WriteControl(websocket.PongMessage, []byte(payload), time.Now().Add(pongWriteTimeout))
	})
	conn.SetReadDeadline(time.Now().Add(livenessTimeout))
	for {
		_, data, err := conn.ReadMessage()
		if err != nil {
			return advanced, false, err
		}
		conn.SetReadDeadline(time.Now().Add(livenessTimeout))
		message, err := Decode(data, c.Logger)
		if err != nil {
			c.Logger.Error("undecodable firehose frame", "host", c.Host, "err", err)
			continue
		}
		resync, err := c.dispatch(ctx, message, &cursor)
		if resync {
			return advanced, true, nil
		}
		if err != nil {
			return false, false, err
		}
		if message.Type == TypeCommit {
			advanced = true
		}
	}
}

func (c *Consumer) dispatch(ctx context.Context, message Message, cursor *int64) (bool, error) {
	if message.Type == TypeCommit {
		return c.commit(ctx, message, cursor)
	}
	if c.unreachable(message) {
		c.Logger.Warn("firehose can't serve our cursor, resuming live", "host", c.Host, "error", c.resumeReason(message))
		replay := int64(0)
		if c.OutdatedReplay != nil {
			replay = c.OutdatedReplay(ctx)
		}
		*cursor = replay
		if err := c.StoreCursor(ctx, replay); err != nil {
			return false, fmt.Errorf("storing cursor: %w", err)
		}
		return true, nil
	}
	if c.Handle != nil {
		if err := c.Handle(ctx, message); err != nil {
			c.Logger.Error("firehose handler failed", "host", c.Host, "frame", message.Type, "err", err)
		}
	}
	return false, nil
}

func (c *Consumer) commit(ctx context.Context, message Message, cursor *int64) (bool, error) {
	if c.Handle != nil {
		if err := c.Handle(ctx, message); err != nil {
			if !c.poison(message.Commit.Seq) {
				return false, fmt.Errorf("frame seq %d: %w", message.Commit.Seq, err)
			}
			c.Logger.Error("handler keeps failing at one frame, skipping it",
				"host", c.Host, "seq", message.Commit.Seq, "attempts", c.poisonAttempts, "err", err)
		}
	}
	*cursor = message.Commit.Seq
	if err := c.StoreCursor(ctx, *cursor); err != nil {
		return false, fmt.Errorf("storing cursor: %w", err)
	}
	return false, nil
}

func (c *Consumer) poison(seq int64) bool {
	if seq != c.poisonSeq {
		c.poisonSeq = seq
		c.poisonAttempts = 0
		c.poisonSince = c.now()
	}
	c.poisonAttempts++
	return c.poisonAttempts >= c.MaxHandlerAttempts && c.now().Sub(c.poisonSince) >= c.PoisonGrace
}

func (c *Consumer) unreachable(message Message) bool {
	if message.Type == TypeError {
		return message.Error == "FutureCursor"
	}
	return message.Type == TypeInfo && message.InfoName == "OutdatedCursor"
}

func (c *Consumer) resumeReason(message Message) string {
	if message.Type == TypeError {
		return message.Error
	}
	return message.InfoName
}

func (c *Consumer) url(cursor int64) string {
	scheme := "wss"
	if c.NoTLS {
		scheme = "ws"
	}
	endpoint := url.URL{Scheme: scheme, Host: c.Host, Path: "/xrpc/" + subscribeReposNS}
	if cursor > 0 || (cursor == 0 && c.ReplayFromStart) {
		endpoint.RawQuery = "cursor=" + fmt.Sprint(cursor)
	}
	return endpoint.String()
}

func (c *Consumer) fill() {
	c.MaxHandlerAttempts = cmp.Or(c.MaxHandlerAttempts, defaultMaxHandlerAttempts)
	c.PoisonGrace = cmp.Or(c.PoisonGrace, defaultPoisonGrace)
	c.Dialer = cmp.Or(c.Dialer, websocket.DefaultDialer)
	c.Logger = cmp.Or(c.Logger, slog.Default())
	if c.now == nil {
		c.now = time.Now
	}
}
