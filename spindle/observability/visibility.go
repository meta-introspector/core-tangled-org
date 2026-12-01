package observability

import (
	"context"
	"net/http"
	"sync/atomic"

	"github.com/bluesky-social/indigo/atproto/syntax"
	"go.opentelemetry.io/otel/attribute"
	"go.opentelemetry.io/otel/trace"
	"tangled.org/core/spindle/db"
)

const VisibilityKey = "tangled.visibility"

type Visibility string

const (
	VisibilityUnknown Visibility = "unknown"
	VisibilityPublic  Visibility = "public"
	VisibilityPrivate Visibility = "private"
)

func ParseVisibility(value string) Visibility {
	switch Visibility(value) {
	case VisibilityPublic, VisibilityPrivate:
		return Visibility(value)
	default:
		return VisibilityUnknown
	}
}

func VisibilityFromPrivate(private *bool) Visibility {
	if private == nil {
		return VisibilityUnknown
	}
	if *private {
		return VisibilityPrivate
	}
	return VisibilityPublic
}

func RepoVisibility(ctx context.Context, d *db.DB, did syntax.DID) Visibility {
	private, _ := d.RepoPrivacy(ctx, did)
	return VisibilityFromPrivate(private)
}

func (v Visibility) Join(other Visibility) Visibility {
	if v == VisibilityPrivate || other == VisibilityPrivate {
		return VisibilityPrivate
	}
	if v == VisibilityPublic && other == VisibilityPublic {
		return VisibilityPublic
	}
	return VisibilityUnknown
}

type visibilityKey struct{}

type requestVisibility struct{ value atomic.Value }

func WithVisibility(ctx context.Context, visibility Visibility) context.Context {
	return context.WithValue(ctx, visibilityKey{}, visibility)
}

func VisibilityFromContext(ctx context.Context) Visibility {
	switch v := ctx.Value(visibilityKey{}).(type) {
	case Visibility:
		return v
	case *requestVisibility:
		if visibility, ok := v.value.Load().(Visibility); ok {
			return visibility
		}
	}
	return VisibilityUnknown
}

func StartRepoSpan(ctx context.Context, name string, opts ...trace.SpanStartOption) (context.Context, trace.Span) {
	visibility := attribute.String(VisibilityKey, string(VisibilityFromContext(ctx)))
	return Tracer().Start(ctx, name, append(opts, trace.WithAttributes(visibility))...)
}

func WithRequestVisibility(next http.Handler) http.Handler {
	return http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		ctx := r.Context()
		if _, ok := ctx.Value(visibilityKey{}).(*requestVisibility); !ok {
			ctx = context.WithValue(ctx, visibilityKey{}, &requestVisibility{})
			SetRequestVisibility(ctx, VisibilityUnknown)
			r = r.WithContext(ctx)
		}
		next.ServeHTTP(w, r)
	})
}

func SetRequestVisibility(ctx context.Context, visibility Visibility) {
	if scope, ok := ctx.Value(visibilityKey{}).(*requestVisibility); ok {
		scope.value.Store(visibility)
		trace.SpanFromContext(ctx).SetAttributes(attribute.String(VisibilityKey, string(visibility)))
	}
}
