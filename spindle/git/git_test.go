package git

import (
	"bufio"
	"context"
	"io"
	"net"
	"path/filepath"
	"strings"
	"sync"
	"testing"
	"time"
)

// hangingKnot keeps the child process alive until the client closes its socket
func hangingKnot(t *testing.T) (url string, asked, dropped <-chan struct{}) {
	t.Helper()

	ln, err := net.Listen("tcp", "127.0.0.1:0")
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { ln.Close() })

	askedCh := make(chan struct{})
	droppedCh := make(chan struct{})
	var askOnce, dropOnce sync.Once

	go func() {
		for {
			conn, err := ln.Accept()
			if err != nil {
				return
			}
			go func() {
				defer conn.Close()
				br := bufio.NewReader(conn)
				for {
					line, err := br.ReadString('\n')
					if err != nil {
						return
					}
					if strings.TrimSpace(line) == "" {
						break
					}
				}
				io.WriteString(conn, "HTTP/1.1 200 OK\r\n"+
					"Content-Type: application/x-git-upload-pack-advertisement\r\n"+
					"Transfer-Encoding: chunked\r\n\r\n")
				askOnce.Do(func() { close(askedCh) })
				// this ends only when the child process dies
				io.Copy(io.Discard, br)
				dropOnce.Do(func() { close(droppedCh) })
			}()
		}
	}()

	return "http://" + ln.Addr().String(), askedCh, droppedCh
}

func TestRunGitCancelKillsChild(t *testing.T) {
	knot, asked, dropped := hangingKnot(t)
	path := filepath.Join(t.TempDir(), "repo")

	ctx, cancel := context.WithCancel(context.Background())
	defer cancel()

	done := make(chan error, 1)
	go func() { done <- runGit(ctx, "clone", "--no-checkout", "--depth=1", knot+"/repo.git", path) }()

	select {
	case <-asked:
	case err := <-done:
		t.Fatalf("clone returned before it reached the knot: %v", err)
	case <-time.After(30 * time.Second):
		t.Fatal("git never asked the knot for refs")
	}

	cancel()

	select {
	case err := <-done:
		if err == nil {
			t.Fatal("a cancelled clone reported success")
		}
	case <-time.After(15 * time.Second):
		t.Fatal("runGit is still blocked after cancellation")
	}

	select {
	case <-dropped:
	case <-time.After(15 * time.Second):
		t.Fatal("git child outlived the cancelled clone")
	}
}

func TestSparseSyncCancelReleasesRepoLock(t *testing.T) {
	knot, asked, _ := hangingKnot(t)
	path := filepath.Join(t.TempDir(), "repo")

	ctx, cancel := context.WithCancel(context.Background())
	defer cancel()

	done := make(chan error, 1)
	go func() { done <- SparseSyncGitRepo(ctx, knot+"/repo.git", path, "HEAD") }()

	select {
	case <-asked:
	case err := <-done:
		t.Fatalf("sync returned before it reached the knot: %v", err)
	case <-time.After(30 * time.Second):
		t.Fatal("git never asked the knot for refs")
	}

	cancel()

	select {
	case <-done:
	case <-time.After(15 * time.Second):
		t.Fatal("sync is still blocked after cancellation")
	}

	// another request must be able to use this repo
	dead, cancelDead := context.WithCancel(context.Background())
	cancelDead()

	next := make(chan error, 1)
	go func() { next <- SparseSyncGitRepo(dead, knot+"/repo.git", path, "HEAD") }()

	select {
	case <-next:
	case <-time.After(15 * time.Second):
		t.Fatal("a cancelled sync never released the repo lock")
	}
}
