package knotfeed

import (
	"bytes"
	"context"
	"errors"
	"io"
	"log/slog"
	"net/http"
	"net/http/httptest"
	"slices"
	"sync/atomic"
	"testing"
	"time"

	comatproto "github.com/bluesky-social/indigo/api/atproto"
	lexutil "github.com/bluesky-social/indigo/lex/util"
	"github.com/gorilla/websocket"
)

func poisonTestLogger() *slog.Logger {
	return slog.New(slog.NewTextHandler(io.Discard, nil))
}

func commitFrameForSeq(t *testing.T, seq int64) []byte {
	t.Helper()
	var payload bytes.Buffer
	evt := comatproto.SyncSubscribeRepos_Commit{
		Repo:   "did:plc:scallop",
		Seq:    seq,
		Rev:    "3lb2xkw2qrs2j",
		Commit: lexutil.LexLink(testCid(t)),
	}
	if err := evt.MarshalCBOR(&payload); err != nil {
		t.Fatalf("MarshalCBOR: %v", err)
	}
	return append(headerFrame(t, "t", "#commit"), payload.Bytes()...)
}

func frameOnceServer(t *testing.T, frame []byte) *httptest.Server {
	t.Helper()
	upgrader := websocket.Upgrader{}
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		conn, err := upgrader.Upgrade(w, r, nil)
		if err != nil {
			return
		}
		if err := conn.WriteMessage(websocket.BinaryMessage, frame); err != nil {
			return
		}
		_ = conn.WriteControl(websocket.CloseMessage,
			websocket.FormatCloseMessage(websocket.CloseNormalClosure, ""), time.Now().Add(time.Second))
		conn.Close()
	}))
	t.Cleanup(srv.Close)
	return srv
}

func poisonConsumer(srv *httptest.Server, cursor *atomic.Int64, stored *atomic.Int64, now *atomic.Int64, grace time.Duration) *Consumer {
	return &Consumer{
		Host:   srv.Listener.Addr().String(),
		NoTLS:  true,
		Logger: poisonTestLogger(),

		LoadCursor: func(context.Context) (int64, error) {
			return cursor.Load(), nil
		},
		StoreCursor: func(_ context.Context, seq int64) error {
			cursor.Store(seq)
			stored.Store(seq)
			return nil
		},
		Handle: func(context.Context, Message) error {
			return errors.New("boom")
		},

		MaxHandlerAttempts: 3,
		PoisonGrace:        grace,
		now: func() time.Time {
			return time.Unix(0, now.Load())
		},
	}
}

func poisonSequence(t *testing.T, c *Consumer, now, stored *atomic.Int64) []int64 {
	t.Helper()
	var seen []int64
	for attempt := range 3 {
		now.Store(int64(attempt+1) * 6 * int64(time.Minute))
		_, _, _ = c.session(context.Background())
		seen = append(seen, stored.Load())
	}
	return seen
}

func TestPoisonFrameSkipsAfterThreeFailuresAcrossTheGrace(t *testing.T) {
	srv := frameOnceServer(t, commitFrameForSeq(t, 100))

	var cursor, stored, now atomic.Int64
	c := poisonConsumer(srv, &cursor, &stored, &now, defaultPoisonGrace)

	if seen := poisonSequence(t, c, &now, &stored); !slices.Equal(seen, []int64{0, 0, 100}) {
		t.Fatalf("cursor stores per attempt = %v, want [0 0 100] once the poison lands", seen)
	}
}

func TestPoisonFrameHoldsWhileFailuresStayInsideTheGrace(t *testing.T) {
	srv := frameOnceServer(t, commitFrameForSeq(t, 100))

	var cursor, stored, now atomic.Int64
	c := poisonConsumer(srv, &cursor, &stored, &now, time.Hour)

	if seen := poisonSequence(t, c, &now, &stored); !slices.Equal(seen, []int64{0, 0, 0}) {
		t.Fatalf("cursor stores per attempt = %v, want all zero while inside the grace", seen)
	}
}
