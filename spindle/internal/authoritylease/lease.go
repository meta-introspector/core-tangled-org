package authoritylease

import (
	"context"
	"errors"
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
		var retry time.Duration
		for ctx.Err() == nil {
			remaining := until.Sub(now())
			if remaining <= 0 {
				return
			}
			delay := min(remaining/2, Lifetime/2)
			if retry > 0 {
				delay = min(remaining, retry)
			}
			timer := time.NewTimer(delay)
			select {
			case <-ctx.Done():
				timer.Stop()
				return
			case <-timer.C:
			}
			deadline := time.AfterFunc(until.Sub(now()), cancel)
			next, err := check(ctx)
			if !deadline.Stop() || !now().Before(until) {
				return
			}
			if errors.Is(err, ErrUnavailable) {
				retry = min(time.Second, max(100*time.Millisecond, retry*2))
				continue
			}
			if err != nil {
				return
			}
			retry, until = 0, next
		}
	}()
	return ctx, cancel
}
