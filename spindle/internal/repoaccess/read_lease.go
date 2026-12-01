package repoaccess

import (
	"context"
	"time"

	"tangled.org/core/spindle/internal/authoritylease"
)

func (g ReadGrant) Watch(ctx context.Context) (context.Context, context.CancelFunc) {
	if g.scope.access == nil {
		ctx, cancel := context.WithCancel(ctx)
		cancel()
		return ctx, cancel
	}
	return authoritylease.Watch(ctx, g.scope.leaseUntil, g.scope.access.now, func(ctx context.Context) (time.Time, error) {
		next, err := g.Renew(ctx)
		if err == nil {
			g = next
		}
		return next.scope.leaseUntil, err
	})
}
