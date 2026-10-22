package nixery

import (
	"context"
	"errors"
	"testing"

	"tangled.org/core/spindle/config"
)

// records what the pool asked for, or refuses it
type fakeDocker struct {
	ensured []string
	fail    error
}

func (f *fakeDocker) ensure(_ context.Context, name string) error {
	if f.fail != nil {
		return f.fail
	}
	f.ensured = append(f.ensured, name)
	return nil
}

func (f *fakeDocker) networks() map[string]int {
	counts := map[string]int{}
	for _, name := range f.ensured {
		counts[name]++
	}
	return counts
}

func TestSeatNetworksGiveConcurrentWorkflowsDifferentNetworks(t *testing.T) {
	docker := &fakeDocker{}
	seats := newSeatNetworks("hel-1", docker.ensure)

	first, _, err := seats.take(context.Background())
	if err != nil {
		t.Fatal(err)
	}
	second, _, err := seats.take(context.Background())
	if err != nil {
		t.Fatal(err)
	}

	if first == second {
		t.Fatalf("two concurrent workflows share network %q", first)
	}
	if want := "spindle-wf-hel-1-1"; second != want {
		t.Fatalf("second seat = %q, want %q", second, want)
	}
}

func TestSeatNetworksReuseReleasedSeats(t *testing.T) {
	docker := &fakeDocker{}
	seats := newSeatNetworks("hel-1", docker.ensure)

	name, release, err := seats.take(context.Background())
	if err != nil {
		t.Fatal(err)
	}
	release()

	again, _, err := seats.take(context.Background())
	if err != nil {
		t.Fatal(err)
	}
	if again != name {
		t.Fatalf("released seat was not reused: got %q, want %q", again, name)
	}
	if counts := docker.networks(); len(counts) != 1 || counts[name] != 2 {
		t.Fatalf("pool networks = %v, want only %q", counts, name)
	}
}

func TestSeatNetworksReleaseIsIdempotent(t *testing.T) {
	docker := &fakeDocker{}
	seats := newSeatNetworks("hel-1", docker.ensure)

	_, release, err := seats.take(context.Background())
	if err != nil {
		t.Fatal(err)
	}
	release()
	release()

	first, _, err := seats.take(context.Background())
	if err != nil {
		t.Fatal(err)
	}
	second, _, err := seats.take(context.Background())
	if err != nil {
		t.Fatal(err)
	}
	if first == second {
		t.Fatalf("a double release handed seat %q to two workflows", first)
	}
}

func TestSeatNetworksReturnSeatsWhoseNetworkCannotBeCreated(t *testing.T) {
	docker := &fakeDocker{fail: errors.New("all predefined address pools have been fully subnetted")}
	seats := newSeatNetworks("hel-1", docker.ensure)

	if _, _, err := seats.take(context.Background()); err == nil {
		t.Fatal("take succeeded although the network could not be created")
	}

	docker.fail = nil
	name, _, err := seats.take(context.Background())
	if err != nil {
		t.Fatal(err)
	}
	if want := "spindle-wf-hel-1-0"; name != want {
		t.Fatalf("seat = %q, want %q", name, want)
	}
}

func TestNetworkNamespaceNamesThePoolAfterTheEngineProcess(t *testing.T) {
	for _, tc := range []struct {
		name string
		cfg  config.Config
		want string
	}{
		{"defaults", config.Config{}, "spindle"},
		{
			"logging service name",
			config.Config{Logging: config.Logging{ServiceName: "spindle-executor-hel-1"}},
			"spindle-executor-hel-1",
		},
		{
			"tracing service name fallback",
			config.Config{Tracing: config.Tracing{ServiceName: "spindle-executor-hel-1"}},
			"spindle-executor-hel-1",
		},
		{
			"unsanitized service name",
			config.Config{Logging: config.Logging{ServiceName: "Executor Hel 1!"}},
			"executor-hel-1",
		},
	} {
		t.Run(tc.name, func(t *testing.T) {
			if got := networkNamespace(&tc.cfg); got != tc.want {
				t.Fatalf("networkNamespace() = %q, want %q", got, tc.want)
			}
		})
	}
}

func TestSeatOwnerRecognisesNetworksLabelledBeforeTheRename(t *testing.T) {
	for name, labels := range map[string]map[string]string{
		"current": {seatOwnerLabel: "spindle"},
		"legacy":  {legacySeatOwnerLabel: "spindle"},
	} {
		if got := seatOwner(labels); got != "spindle" {
			t.Errorf("%s: seatOwner = %q, want spindle", name, got)
		}
	}
	if got := seatOwner(map[string]string{seatOwnerLabel: "new", legacySeatOwnerLabel: "old"}); got != "new" {
		t.Errorf("both labels: seatOwner = %q, want the current one to win", got)
	}
	if got := seatOwner(nil); got != "" {
		t.Errorf("unlabelled network: seatOwner = %q, want empty", got)
	}
}
