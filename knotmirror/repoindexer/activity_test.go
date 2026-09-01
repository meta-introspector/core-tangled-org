package repoindexer

import (
	"bytes"
	"context"
	"fmt"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"testing"
	"time"

	"tangled.org/core/knotmirror/db"
)

func activityGit(t testing.TB, dir string, env map[string]string, args ...string) {
	t.Helper()
	cmd := exec.Command("git", append([]string{"-C", dir}, args...)...)
	cmd.Env = os.Environ()
	for key, value := range env {
		cmd.Env = append(cmd.Env, key+"="+value)
	}
	if out, err := cmd.CombinedOutput(); err != nil {
		t.Fatalf("git %v: %v: %s", args, err, out)
	}
}

func activityCommit(t testing.TB, dir, filename, committer string, at time.Time) {
	t.Helper()
	if err := os.WriteFile(filepath.Join(dir, filename), []byte(filename), 0o600); err != nil {
		t.Fatal(err)
	}
	activityGit(t, dir, nil, "add", filename)
	date := at.Format(time.RFC3339)
	activityGit(t, dir, map[string]string{
		"GIT_AUTHOR_NAME":     "author",
		"GIT_AUTHOR_EMAIL":    "not-the-committer@example.com",
		"GIT_AUTHOR_DATE":     date,
		"GIT_COMMITTER_NAME":  "committer",
		"GIT_COMMITTER_EMAIL": committer,
		"GIT_COMMITTER_DATE":  date,
	}, "commit", "-q", "-m", filename)
}

func activityFixture(t testing.TB) (string, time.Time) {
	t.Helper()
	dir := t.TempDir()
	activityGit(t, dir, nil, "init", "-q", "-b", "main")
	current := monthStart(time.Now().UTC())
	activityCommit(t, dir, "base", "did:plc:alice", current.AddDate(0, -2, 1))
	activityGit(t, dir, nil, "branch", "feature")
	activityCommit(t, dir, "main", "did:plc:alice", current.AddDate(0, 0, 1))
	activityGit(t, dir, nil, "checkout", "-q", "feature")
	activityCommit(t, dir, "feature", "did:plc:bob", current.AddDate(0, -1, 1))
	activityGit(t, dir, nil, "checkout", "-q", "main")
	return dir, current
}

func TestScanCommitActivityUsesCommittersAndUTCMonths(t *testing.T) {
	dir, current := activityFixture(t)
	refs, err := currentBranchRefs(context.Background(), dir)
	if err != nil {
		t.Fatal(err)
	}
	var got []db.CommitActivity
	inserted, err := scanCommitActivity(
		context.Background(),
		dir,
		refs,
		nil,
		current.AddDate(0, -23, 0),
		current.AddDate(0, 1, 0),
		func(batch []db.CommitActivity) (int64, error) {
			got = append(got, batch...)
			return int64(len(batch)), nil
		},
	)
	if err != nil {
		t.Fatal(err)
	}
	if inserted != 3 || len(got) != 3 {
		t.Fatalf("inserted %d commits: %#v", inserted, got)
	}
	counts := make(map[string]map[string]int)
	for _, commit := range got {
		if counts[commit.Committer] == nil {
			counts[commit.Committer] = make(map[string]int)
		}
		counts[commit.Committer][commit.Month]++
	}
	if counts["did:plc:alice"][current.Format(time.DateOnly)] != 1 {
		t.Fatalf("alice current month counts: %#v", counts)
	}
	if counts["did:plc:alice"][current.AddDate(0, -2, 0).Format(time.DateOnly)] != 1 {
		t.Fatalf("alice old month counts: %#v", counts)
	}
	if counts["did:plc:bob"][current.AddDate(0, -1, 0).Format(time.DateOnly)] != 1 {
		t.Fatalf("bob counts: %#v", counts)
	}
	if _, ok := counts["not-the-committer@example.com"]; ok {
		t.Fatalf("author was counted instead of committer: %#v", counts)
	}
}

func TestScanCommitActivityExcludesPreviouslyMirroredReachability(t *testing.T) {
	dir, current := activityFixture(t)
	previous, err := currentBranchRefs(context.Background(), dir)
	if err != nil {
		t.Fatal(err)
	}
	activityCommit(t, dir, "new", "did:plc:carol", current.AddDate(0, 0, 2))
	refs, err := currentBranchRefs(context.Background(), dir)
	if err != nil {
		t.Fatal(err)
	}
	var got []db.CommitActivity
	inserted, err := scanCommitActivity(
		context.Background(),
		dir,
		refs,
		previous,
		current.AddDate(0, -23, 0),
		current.AddDate(0, 1, 0),
		func(batch []db.CommitActivity) (int64, error) {
			got = append(got, batch...)
			return int64(len(batch)), nil
		},
	)
	if err != nil {
		t.Fatal(err)
	}
	if inserted != 1 || len(got) != 1 || got[0].Committer != "did:plc:carol" {
		t.Fatalf("delta = %#v, inserted = %d", got, inserted)
	}
}

func TestScanCommitActivityFallsBackWhenPreviousObjectsAreGone(t *testing.T) {
	dir, current := activityFixture(t)
	refs, err := currentBranchRefs(context.Background(), dir)
	if err != nil {
		t.Fatal(err)
	}
	var got int64
	inserted, err := scanCommitActivity(
		context.Background(), dir, refs,
		[]db.CommitRef{{Name: "refs/heads/old", OID: strings.Repeat("f", 40)}},
		current.AddDate(0, -23, 0), current.AddDate(0, 1, 0),
		func(batch []db.CommitActivity) (int64, error) {
			got += int64(len(batch))
			return int64(len(batch)), nil
		},
	)
	if err != nil {
		t.Fatal(err)
	}
	if inserted != 3 || got != 3 {
		t.Fatalf("fallback inserted %d, saved %d", inserted, got)
	}
}

func TestScanCommitActivityDeduplicatesBranchesAndRetries(t *testing.T) {
	dir, current := activityFixture(t)
	activityGit(t, dir, nil, "branch", "same-as-main", "main")
	refs, err := currentBranchRefs(context.Background(), dir)
	if err != nil {
		t.Fatal(err)
	}
	seen := make(map[string]struct{})
	save := func(batch []db.CommitActivity) (int64, error) {
		var inserted int64
		for _, commit := range batch {
			if _, ok := seen[commit.OID]; ok {
				continue
			}
			seen[commit.OID] = struct{}{}
			inserted++
		}
		return inserted, nil
	}
	for run, want := range []int64{3, 0} {
		got, err := scanCommitActivity(
			context.Background(), dir, refs, nil,
			current.AddDate(0, -23, 0), current.AddDate(0, 1, 0), save,
		)
		if err != nil {
			t.Fatal(err)
		}
		if got != want {
			t.Fatalf("run %d inserted %d, want %d", run, got, want)
		}
	}
}

func fastImportActivityRepo(b *testing.B, commits int) string {
	b.Helper()
	dir := b.TempDir()
	activityGit(b, dir, nil, "init", "-q", "--bare")
	var stream bytes.Buffer
	stream.WriteString("blob\nmark :1\ndata 1\nx\n")
	base := time.Now().UTC().Add(-30 * 24 * time.Hour).Unix()
	for i := range commits {
		fmt.Fprintf(&stream, "commit refs/heads/main\nmark :%d\n", i+2)
		fmt.Fprintf(&stream, "author author <author@example.com> %d +0000\n", base+int64(i))
		fmt.Fprintf(&stream, "committer committer <did:plc:actor%d> %d +0000\n", i%100, base+int64(i))
		stream.WriteString("data 1\nx\n")
		if i > 0 {
			fmt.Fprintf(&stream, "from :%d\n", i+1)
		}
		stream.WriteString("M 100644 :1 file\n\n")
	}
	cmd := exec.Command("git", "-C", dir, "fast-import", "--quiet")
	cmd.Stdin = &stream
	if out, err := cmd.CombinedOutput(); err != nil {
		b.Fatalf("fast-import: %v: %s", err, out)
	}
	return dir
}

func BenchmarkScanCommitActivity10k(b *testing.B) {
	dir := fastImportActivityRepo(b, 10_000)
	refs, err := currentBranchRefs(context.Background(), dir)
	if err != nil {
		b.Fatal(err)
	}
	current := monthStart(time.Now().UTC())
	b.ReportAllocs()
	b.ResetTimer()
	for range b.N {
		count, err := scanCommitActivity(
			context.Background(), dir, refs, nil,
			current.AddDate(0, -23, 0), current.AddDate(0, 1, 0),
			func(batch []db.CommitActivity) (int64, error) { return int64(len(batch)), nil },
		)
		if err != nil {
			b.Fatal(err)
		}
		if count != 10_000 {
			b.Fatalf("got %d commits", count)
		}
	}
}
