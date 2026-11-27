package authoritylease

import (
	"context"
	"time"
)

const Lifetime = 10 * time.Second

func Watch(parent context.Context, until time.Time, now func() time.Time, check func(context.Context) (time.Time, error)) (context.Context, context.CancelFunc) {
	ctx, cancel := context.WithCancel(parent)
	if !now().Before(until) {
		cancel()
		return ctx, cancel
	}
	go func() {
		defer cancel()
		for ctx.Err() == nil {
			remaining := until.Sub(now())
			if remaining <= 0 {
				return
			}
			timer := time.NewTimer(min(remaining/2, Lifetime/2))
			select {
			case <-ctx.Done():
				timer.Stop()
				return
			case <-timer.C:
			}
			deadline := time.AfterFunc(until.Sub(now()), cancel)
			next, err := check(ctx)
			if !deadline.Stop() || err != nil {
				return
			}
			until = next
		}
	}()
	return ctx, cancel
}
