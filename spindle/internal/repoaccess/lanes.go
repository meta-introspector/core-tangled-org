package repoaccess

import (
	"context"
	"errors"
	"net/url"
	"strings"
	"sync"

	"github.com/bluesky-social/indigo/atproto/syntax"
	"tangled.org/core/spindle/db"
	"tangled.org/core/spindle/knotclient"
)

type renewalKey struct{}

func WithRenewal(ctx context.Context) context.Context {
	return context.WithValue(ctx, renewalKey{}, true)
}

type observationLane struct {
	lookup         chan struct{}
	limit, perHost int
	mu             sync.Mutex
	changed        chan struct{}
	total          int
	hosts          map[string]int
}

func newObservationLane(limit, perHost int) *observationLane {
	return &observationLane{limit: limit, perHost: perHost, lookup: make(chan struct{}, limit), changed: make(chan struct{}), hosts: make(map[string]int)}
}

func (l *observationLane) acquire(ctx context.Context, knot knotclient.Knot, wait bool) (func(), error) {
	endpoint := url.URL{Host: knot.Host}
	host := strings.ToLower(strings.TrimSuffix(endpoint.Hostname(), "."))
	for ctx.Err() == nil {
		l.mu.Lock()
		if l.total < l.limit && l.hosts[host] < l.perHost {
			l.total++
			l.hosts[host]++
			l.mu.Unlock()
			return func() {
				defer l.mu.Unlock()
				l.mu.Lock()
				l.total--
				l.hosts[host]--
				if l.hosts[host] == 0 {
					delete(l.hosts, host)
				}
				close(l.changed)
				l.changed = make(chan struct{})
			}, nil
		}
		changed := l.changed
		l.mu.Unlock()
		if !wait {
			break
		}
		select {
		case <-changed:
		case <-ctx.Done():
		}
	}
	return nil, ErrAuthorityUnavailable
}

func (a *Access) observationLane(ctx context.Context, anonymous bool) *observationLane {
	if anonymous {
		return a.anonymous
	}
	if ctx.Value(renewalKey{}) == true {
		return a.renewal
	}
	return a.interactive
}

func (a *Access) observeKnot(ctx context.Context, did syntax.DID, anonymous bool) (knotclient.Knot, func(), error) {
	return a.observeKnotIn(ctx, a.observationLane(ctx, anonymous), did, anonymous)
}

func (a *Access) observeKnotIn(ctx context.Context, lane *observationLane, did syntax.DID, anonymous bool) (knotclient.Knot, func(), error) {
	if anonymous {
		select {
		case lane.lookup <- struct{}{}:
		default:
			return knotclient.Knot{}, nil, ErrAuthorityUnavailable
		}
	} else {
		select {
		case lane.lookup <- struct{}{}:
		case <-ctx.Done():
			return knotclient.Knot{}, nil, ErrAuthorityUnavailable
		}
	}
	resolve := a.knots.AuthorityKnot
	if anonymous {
		resolve = a.knots.KnotOf
	}
	knot, err := resolve(ctx, did)
	<-lane.lookup
	if err != nil {
		return knotclient.Knot{}, nil, authorityFailure(err)
	}
	release, err := lane.acquire(ctx, knot, !anonymous)
	return knot, release, err
}

func refreshAfter(err error) bool {
	return errors.Is(err, ErrRefused) && !errors.Is(err, ErrAuthorityUnavailable)
}

func (a *Access) observeManifest(ctx context.Context, did syntax.DID, anonymous, legacy bool) (knotclient.Knot, *db.Repo, bool, func(), error) {
	knot, release, err := a.observeKnot(ctx, did, anonymous)
	if err != nil {
		return knotclient.Knot{}, nil, false, nil, err
	}
	repo, private, err := a.manifestAtLegacy(ctx, knot, did, legacy)
	if !anonymous && refreshAfter(err) {
		next, resolveErr := a.knots.KnotOfFresh(ctx, did)
		if resolveErr != nil {
			release()
			return knotclient.Knot{}, nil, false, nil, authorityFailure(resolveErr)
		}
		if next != knot {
			release()
			knot = next
			release, err = a.observationLane(ctx, false).acquire(ctx, knot, true)
			if err != nil {
				return knotclient.Knot{}, nil, false, nil, err
			}
			repo, private, err = a.manifestAtLegacy(ctx, knot, did, legacy)
		}
	}
	if err != nil {
		release()
		return knotclient.Knot{}, nil, false, nil, err
	}
	return knot, repo, private, release, nil
}
