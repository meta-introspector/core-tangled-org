package main

import (
	"context"
	"encoding/base64"
	"encoding/json"
	"fmt"
	"log"
	"log/slog"
	"os"
	"strconv"
	"strings"
	"time"

	"tangled.org/core/api/org_tangled"
	"tangled.org/core/jetstream"
	"tangled.org/core/repoident"
)

const (
	refsRkey = "self"
	// a full queue pauses the stream instead of dropping the push
	queueFullRetry = time.Second
)

// subscribeRefs indexes every repo's default branch whenever its refs snapshot changes on the jetstream
func (s *IndexServer) subscribeRefs(ctx context.Context) (<-chan struct{}, error) {
	jc, err := jetstream.NewJetstreamClient(s.cfg.JetstreamEndpoint, []string{org_tangled.GitRefsNSID}, nil, slog.Default(), cursorFile(s.cfg.JetstreamCursorFile), false, false)
	if err != nil {
		return nil, err
	}
	jc.SetGapHandler(func(context.Context) {
		log.Printf("jetstream no longer has every event since the saved cursor; re-index missed repos with /admin/enqueueIndex")
	})
	if err := jc.StartJetstream(ctx, s.handleRefs); err != nil {
		return nil, err
	}
	return jc.Done(), nil
}

func (s *IndexServer) handleRefs(ctx context.Context, evt *jetstream.Event) error {
	req, ok := refsIndexRequest(evt)
	if !ok {
		return nil
	}
	ticket := jetstream.Hold(ctx)
	for !s.queue.Enqueue(req, ticket) {
		select {
		case <-ctx.Done():
			ticket.Drop()
			return ctx.Err()
		case <-time.After(queueFullRetry):
		}
	}
	return nil
}

func refsIndexRequest(evt *jetstream.Event) (indexRequest, bool) {
	c := evt.Commit
	if evt.Kind != jetstream.EventKindCommit || c == nil || c.Collection != org_tangled.GitRefsNSID || c.RKey != refsRkey {
		return indexRequest{}, false
	}
	if c.Operation != jetstream.CommitOperationCreate && c.Operation != jetstream.CommitOperationUpdate {
		return indexRequest{}, false
	}
	repo, err := repoident.NewRepoDid(evt.Did)
	if err != nil {
		log.Printf("skipping refs record: %v", err)
		return indexRequest{}, false
	}
	// not org_tangled.GitRefs: hydrant pads $bytes, which LexBytes refuses
	var record struct {
		DefaultBranch string `json:"defaultBranch"`
		Refs          struct {
			Bytes string `json:"$bytes"`
		} `json:"refs"`
	}
	if err := json.Unmarshal(c.Record, &record); err != nil {
		log.Printf("skipping undecodable refs record of %s: %v", repo, err)
		return indexRequest{}, false
	}
	refs, err := base64.RawStdEncoding.DecodeString(strings.TrimRight(record.Refs.Bytes, "="))
	if err != nil {
		log.Printf("skipping undecodable refs record of %s: %v", repo, err)
		return indexRequest{}, false
	}
	var branch branchName
	if err := branch.UnmarshalText([]byte(record.DefaultBranch)); err != nil {
		log.Printf("skipping refs record of %s: %v", repo, err)
		return indexRequest{}, false
	}
	for line := range strings.Lines(string(refs)) {
		sha, ref, ok := strings.Cut(strings.TrimSpace(line), " ")
		if !ok || ref != branch.Ref() {
			continue
		}
		var version objectID
		if err := version.UnmarshalText([]byte(sha)); err != nil {
			log.Printf("skipping refs record of %s: %v", repo, err)
			return indexRequest{}, false
		}
		return indexRequest{Repo: repo, Branches: []indexBranch{{Name: branch, Version: version}}}, true
	}
	// nothing pushed to the default branch yet
	return indexRequest{}, false
}

type cursorFile string

func (f cursorFile) GetLastTimeUs() (int64, error) {
	raw, err := os.ReadFile(string(f))
	if err != nil {
		return 0, err
	}
	us, err := strconv.ParseInt(strings.TrimSpace(string(raw)), 10, 64)
	if err != nil {
		return 0, fmt.Errorf("cursor file %s: %w", f, err)
	}
	return us, nil
}

// rename so a crash mid-write can't leave a torn cursor
func (f cursorFile) SaveLastTimeUs(us int64) error {
	tmp := string(f) + ".tmp"
	if err := os.WriteFile(tmp, []byte(strconv.FormatInt(us, 10)), 0o644); err != nil {
		return err
	}
	return os.Rename(tmp, string(f))
}
