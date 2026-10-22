package nixery

import (
	"context"
	"fmt"
	"strings"
	"sync"

	"github.com/docker/docker/api/types/network"
	"github.com/docker/docker/client"
	"tangled.org/core/spindle/config"
)

const (
	// one bridge per running workflow, so concurrent workflows can't reach
	// each other
	seatNetworkPrefix = "spindle-wf"
	// seats are host-global, so a seat records which engine made it and we only
	// adopt our own
	seatOwnerLabel = "org.tangled.pipeline/engine"
	// networks outlive the process, so seats made before the rename still carry this
	legacySeatOwnerLabel = "sh.tangled.pipeline/engine"
)

// seat networks are recycled, so an engine owns at most as many as its peak
// concurrency, not one per workflow it has run
type seatNetworks struct {
	owner  string
	ensure func(ctx context.Context, name string) error

	mu   sync.Mutex
	busy []bool
	free []int
}

func newSeatNetworks(owner string, ensure func(context.Context, string) error) *seatNetworks {
	return &seatNetworks{owner: owner, ensure: ensure}
}

func (s *seatNetworks) take(ctx context.Context) (string, func(), error) {
	seat := s.claim()
	name := s.name(seat)
	if err := s.ensure(ctx, name); err != nil {
		s.release(seat)
		return "", nil, err
	}
	return name, func() { s.release(seat) }, nil
}

func (s *seatNetworks) claim() int {
	s.mu.Lock()
	defer s.mu.Unlock()

	if n := len(s.free); n > 0 {
		seat := s.free[n-1]
		s.free = s.free[:n-1]
		s.busy[seat] = true
		return seat
	}
	s.busy = append(s.busy, true)
	return len(s.busy) - 1
}

// release only touches memory, so a canceled workflow still frees its seat, and
// a second release can't hand the seat to two workflows
func (s *seatNetworks) release(seat int) {
	s.mu.Lock()
	defer s.mu.Unlock()

	if seat >= len(s.busy) || !s.busy[seat] {
		return
	}
	s.busy[seat] = false
	s.free = append(s.free, seat)
}

func (s *seatNetworks) name(seat int) string {
	return fmt.Sprintf("%s-%s-%d", seatNetworkPrefix, s.owner, seat)
}

func seatOwner(labels map[string]string) string {
	if owner, ok := labels[seatOwnerLabel]; ok {
		return owner
	}
	return labels[legacySeatOwnerLabel]
}

func (e *Engine) ensureSeatNetwork(ctx context.Context, name, owner string) error {
	docker, err := e.ensureDocker()
	if err != nil {
		return err
	}

	existing, err := docker.NetworkInspect(ctx, name, network.InspectOptions{})
	switch {
	case err == nil:
		if held := seatOwner(existing.Labels); held != owner {
			return fmt.Errorf("network %s is owned by %q, want %q", name, held, owner)
		}
		return nil
	case client.IsErrNotFound(err):
		if _, err := docker.NetworkCreate(ctx, name, network.CreateOptions{
			Driver: "bridge",
			Labels: map[string]string{seatOwnerLabel: owner},
		}); err != nil {
			return fmt.Errorf("creating network %s: %w", name, err)
		}
		return nil
	default:
		return fmt.Errorf("inspecting network %s: %w", name, err)
	}
}

// seats are host-global, so the pool is namespaced by the engine process's own
// name
func networkNamespace(cfg *config.Config) string {
	name := cfg.Logging.ServiceName
	if name == "" {
		name = cfg.Tracing.ServiceName
	}
	if name = sanitizeNamespace(name); name != "" {
		return name
	}
	return "spindle"
}

func sanitizeNamespace(name string) string {
	return strings.Trim(strings.Map(func(r rune) rune {
		switch {
		case r >= 'a' && r <= 'z', r >= '0' && r <= '9', r == '-', r == '_', r == '.':
			return r
		case r >= 'A' && r <= 'Z':
			return r + ('a' - 'A')
		default:
			return '-'
		}
	}, name), "-")
}
