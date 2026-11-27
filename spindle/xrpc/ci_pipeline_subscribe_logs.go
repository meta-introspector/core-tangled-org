package xrpc

import (
	"context"
	"database/sql"
	"encoding/json"
	"errors"
	"fmt"
	"net/http"
	"sync"
	"time"

	"github.com/bluesky-social/indigo/atproto/atclient"
	"github.com/gorilla/websocket"
	"tangled.org/core/api/org_tangled"
	"tangled.org/core/spindle/internal/repoaccess"
	"tangled.org/core/spindle/models"
)

var logWriteTimeout = time.Minute

// clients only send pings and closes, and a big frame from one means something is off
const logReadLimit = 4 << 10

const maxLogWorkflows = 100

var wsUpgrader = websocket.Upgrader{
	ReadBufferSize:  10_000,
	WriteBufferSize: 10_000,
	// browsers drop the socket unless a protocol is echoed. echo the marker, never the token
	Subprotocols: []string{TokenProtocol},
}

func knownWorkflows(have []string, asked []string) (unique []string, missing string) {
	known := make(map[string]struct{}, len(have))
	for _, name := range have {
		known[name] = struct{}{}
	}
	seen := make(map[string]struct{}, len(asked))
	for _, name := range asked {
		if _, ok := known[name]; !ok {
			return nil, name
		}
		if _, dup := seen[name]; !dup {
			seen[name] = struct{}{}
			unique = append(unique, name)
		}
	}
	return unique, ""
}

func (x *Xrpc) handleSubscribeLogs(w http.ResponseWriter, r *http.Request, grant repoaccess.ReadGrant, logs repoaccess.LogGrant, pipeline models.PipelineId, workflows []string) {
	l := x.Logger.With("pipeline", pipeline, "workflows", workflows)

	if len(workflows) == 0 {
		writeJson(w, http.StatusBadRequest, atclient.ErrorBody{Name: "BadRequest", Message: "no workflows specified or found"})
		return
	}
	if len(workflows) > maxLogWorkflows {
		writeJson(w, http.StatusBadRequest, atclient.ErrorBody{Name: "BadRequest", Message: fmt.Sprintf("a stream follows at most %d workflows, ask for fewer", maxLogWorkflows)})
		return
	}

	// 3. upgrade to websocket
	ctx, cancel := grant.Watch(r.Context())
	defer cancel()

	upgrader := wsUpgrader
	// the cors middleware only sets this header for an allowed origin
	if w.Header().Get("Access-Control-Allow-Origin") != "" {
		upgrader.CheckOrigin = func(*http.Request) bool { return true }
	}
	conn, err := upgrader.Upgrade(w, r, w.Header())
	if err != nil {
		l.ErrorContext(r.Context(), "websocket upgrade failed", "err", err)
		return
	}
	defer conn.Close()
	stopClose := context.AfterFunc(ctx, func() { _ = conn.Close() })
	defer stopClose()
	conn.SetReadLimit(logReadLimit)

	lastWriteLk := sync.Mutex{}
	lastWrite := time.Now()

	// Ping loop
	go func() {
		ticker := time.NewTicker(30 * time.Second)
		defer ticker.Stop()

		for {
			select {
			case <-ticker.C:
				lastWriteLk.Lock()
				lw := lastWrite
				lastWriteLk.Unlock()

				if time.Since(lw) < 30*time.Second {
					continue
				}

				if err := conn.WriteControl(websocket.PingMessage, []byte{}, time.Now().Add(5*time.Second)); err != nil {
					l.WarnContext(r.Context(), "failed to ping client", "err", err)
					cancel()
					return
				}
			case <-ctx.Done():
				return
			}
		}
	}()

	conn.SetPingHandler(func(message string) error {
		err := conn.WriteControl(websocket.PongMessage, []byte(message), time.Now().Add(time.Second*60))
		if err == websocket.ErrCloseSent {
			return nil
		}
		return err
	})

	// Read discard loop
	go func() {
		for {
			_, _, err := conn.ReadMessage()
			if err != nil {
				l.WarnContext(r.Context(), "failed to read message from client", "err", err)
				cancel()
				return
			}
		}
	}()

	eventsChan := make(chan org_tangled.CiSubscribePipelineLogs_Event, 128)
	wg := sync.WaitGroup{}

	// 4. start a tail reader goroutine for each workflow
	for _, wf := range workflows {
		wg.Add(1)
		go func(wfName string) {
			defer wg.Done()

			lines, stop, err := x.Access.FollowLogs(ctx, logs, wfName)
			if err != nil {
				if errors.Is(err, sql.ErrNoRows) {
					l.WarnContext(r.Context(), "archived workflow log unavailable", "workflow", wfName, "err", err)
				} else {
					l.ErrorContext(r.Context(), "failed to follow workflow log", "workflow", wfName, "err", err)
				}
				return
			}
			defer stop()

			for {
				select {
				case <-ctx.Done():
					return
				case line, ok := <-lines:
					if !ok || line == nil {
						return
					}

					if line.Err != nil {
						l.WarnContext(r.Context(), "error tailing log file", "workflow", wfName, "err", line.Err)
						return
					}

					var logLine models.LogLine
					if err := json.Unmarshal([]byte(line.Text), &logLine); err != nil {
						// if it's not JSON, treat it as a raw data line
						logLine = models.NewDataLogLine(0, line.Text, "stdout")
					}

					var ev org_tangled.CiSubscribePipelineLogs_Event
					timeStr := logLine.Time.Format(time.RFC3339)
					if logLine.Time.IsZero() {
						timeStr = time.Now().Format(time.RFC3339)
					}

					if logLine.Kind == models.LogKindControl {
						stepKindStr := "user"
						if logLine.StepKind == models.StepKindSystem {
							stepKindStr = "system"
						}
						ev = org_tangled.CiSubscribePipelineLogs_Event{Control: &org_tangled.CiSubscribePipelineLogs_Control{
							Time:     timeStr,
							Workflow: wfName,
							Step:     int64(logLine.StepId),
							Content:  logLine.Content,
							Command:  strptrOrNil(logLine.StepCommand),
							Status:   strptrOrNil(string(logLine.StepStatus)),
							Kind:     strptrOrNil(stepKindStr),
							Outcome:  strptrOrNil(string(logLine.StepOutcome)),
						}}
					} else {
						streamType := logLine.Stream
						if streamType != "stdout" && streamType != "stderr" {
							streamType = "stdout"
						}
						ev = org_tangled.CiSubscribePipelineLogs_Event{Data: &org_tangled.CiSubscribePipelineLogs_Data{
							Time:     timeStr,
							Workflow: wfName,
							Step:     int64(logLine.StepId),
							Content:  logLine.Content + "\n", // Append newline back since logger trims it
							Stream:   streamType,
						}}
					}

					select {
					case eventsChan <- ev:
					case <-ctx.Done():
						return
					}
				}
			}
		}(wf)
	}

	// Closer goroutine for eventsChan
	go func() {
		wg.Wait()
		close(eventsChan)
	}()

	// Main writer loop
	for {
		select {
		case <-ctx.Done():
			return
		case evt, ok := <-eventsChan:
			if ctx.Err() != nil {
				return
			}
			if !ok {
				deadline := time.Now().Add(5 * time.Second)
				msg := websocket.FormatCloseMessage(websocket.CloseNormalClosure, "")
				if err := conn.WriteControl(websocket.CloseMessage, msg, deadline); err != nil {
					l.WarnContext(r.Context(), "failed to send close frame", "err", err)
					return
				}
				select {
				case <-ctx.Done():
				case <-time.After(5 * time.Second):
				}
				return
			}

			// the write deadline is absolute, reset it for every event
			_ = conn.SetWriteDeadline(time.Now().Add(logWriteTimeout))
			wc, err := conn.NextWriter(websocket.BinaryMessage)
			if err != nil {
				l.ErrorContext(r.Context(), "failed to get next writer", "err", err)
				return
			}

			err = evt.Serialize(wc)
			if err != nil {
				l.ErrorContext(r.Context(), "failed to serialize event", "err", err)
				wc.Close()
				return
			}

			if err := wc.Close(); err != nil {
				l.WarnContext(r.Context(), "failed to flush-close event write", "err", err)
				return
			}

			lastWriteLk.Lock()
			lastWrite = time.Now()
			lastWriteLk.Unlock()
		}
	}
}

func strptrOrNil(s string) *string {
	if s == "" {
		return nil
	}
	return &s
}
