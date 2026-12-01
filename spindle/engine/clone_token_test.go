package engine

import (
	"context"
	"encoding/base64"
	"errors"
	"os"
	"slices"
	"strings"
	"sync/atomic"
	"testing"

	"pgregory.net/rapid"
	"tangled.org/core/pbt"
	"tangled.org/core/spindle/models"
)

const testCloneToken = "eyJhbGciOiJFUzI1NiJ9.eyJhdWQiOiJkaWQ6cGxjOmJvbHRsZXNzIn0.Y2xvbmU"

func cloneTokens(eng *echoEngine, name string) []string {
	eng.mu.Lock()
	defer eng.mu.Unlock()
	var tokens []string
	for _, step := range eng.steps[name] {
		tokens = append(tokens, secretValue(step, models.CloneTokenEnvVar))
	}
	return tokens
}

func TestOnlyTheCloneStepGetsTheCloneToken(t *testing.T) {
	eng := newEchoEngine()
	eng.cloneFirst = true
	logPath := runEchoPipeline(t, eng, &models.Pipeline{
		RepoDid:        "did:plc:boltless",
		TrustedSource:  true,
		MintCloneToken: func(context.Context) (string, error) { return testCloneToken, nil },
	}, "build")

	if got := cloneTokens(eng, "build"); !slices.Equal(got, []string{testCloneToken, ""}) {
		t.Fatalf("clone token per step = %q, want it on the clone step alone", got)
	}
	logged, err := os.ReadFile(logPath)
	if err != nil {
		t.Fatal(err)
	}
	if strings.Contains(string(logged), testCloneToken) {
		t.Fatal("the persisted log kept the clone token in the clear")
	}
}

func TestAForkRunClonesWithoutAskingForAToken(t *testing.T) {
	eng := newEchoEngine()
	eng.cloneFirst = true
	var asked atomic.Bool
	runEchoPipeline(t, eng, &models.Pipeline{
		RepoDid:       "did:plc:boltless",
		TrustedSource: false,
		MintCloneToken: func(context.Context) (string, error) {
			asked.Store(true)
			return testCloneToken, nil
		},
	}, "build")

	if asked.Load() {
		t.Fatal("a fork run asked for a token to clone the fork")
	}
	if got := cloneTokens(eng, "build"); !slices.Equal(got, []string{"", ""}) {
		t.Fatalf("clone token per step = %q, want none", got)
	}
}

func TestAFailedMintStillClones(t *testing.T) {
	eng := newEchoEngine()
	eng.cloneFirst = true
	runEchoPipeline(t, eng, &models.Pipeline{
		RepoDid:        "did:plc:boltless",
		TrustedSource:  true,
		MintCloneToken: func(context.Context) (string, error) { return "", errors.New("mill went away") },
	}, "build")

	if got := cloneTokens(eng, "build"); !slices.Equal(got, []string{"", ""}) {
		t.Fatalf("clone token per step = %q, want both steps run without one", got)
	}
}

func TestCloneTokenStaysInTheCloneStepAndOutOfTheLog(t *testing.T) {
	pbt.Check(t, 20, func(t *rapid.T) {
		token := "fake.clone." + rapid.StringMatching(`[a-zA-Z0-9_-]{8,32}`).Draw(t, "token suffix")
		eng := newEchoEngine()
		eng.cloneFirst = true
		var mints atomic.Int32
		path, cleanup, err := startEchoPipeline(eng, &models.Pipeline{
			RepoDid: "did:plc:boltless", TrustedSource: true,
			MintCloneToken: func(context.Context) (string, error) {
				mints.Add(1)
				return token, nil
			},
		}, "build")
		defer cleanup()
		if err != nil {
			t.Fatal(err)
		}
		if got := cloneTokens(eng, "build"); !slices.Equal(got, []string{token, ""}) || mints.Load() != 1 {
			t.Fatalf("clone tokens = %q, mints = %d; want exactly one mint, for the clone step alone", got, mints.Load())
		}
		logged, err := os.ReadFile(path)
		if err != nil {
			t.Fatal(err)
		}
		text := string(logged)
		if strings.Contains(text, token) || strings.Contains(text, base64.RawStdEncoding.EncodeToString([]byte(token))) {
			t.Fatal("the persisted clone log kept a fake credential in the clear")
		}
		for _, marker := range []string{models.CloneTokenEnvVar + "=***", "encoded clone token=***"} {
			if !strings.Contains(text, `"`+marker+`"`) {
				t.Fatalf("the clone token echo did not persist %q", marker)
			}
		}
	})
}
