package serviceauth

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"github.com/golang-jwt/jwt/v5"
	"github.com/hashicorp/golang-lru/v2/expirable"
	"log/slog"
	"net/http"
	"path"
	"slices"
	"strings"
	"sync"
	"time"

	"github.com/bluesky-social/indigo/atproto/auth"
	"github.com/bluesky-social/indigo/atproto/identity"
	"github.com/bluesky-social/indigo/atproto/syntax"
	"tangled.org/core/log"
	xrpcerr "tangled.org/core/xrpc/errors"
)

type contextKey string

const (
	ActorDid      contextKey = "ActorDid"
	ControllerDid contextKey = "ControllerDid"
)

func DidWeb(hostname string) syntax.DID {
	return syntax.DID("did:web:" + strings.ReplaceAll(hostname, ":", "%3A"))
}

type ServiceRkey string

func (r ServiceRkey) String() string { return string(r) }

func RkeyForService(hostname string) (ServiceRkey, error) {
	const maxRkeyLength = 512
	switch rkey, stray := ServiceRkey(DidWeb(hostname)), strings.IndexAny(hostname, ":/%"); {
	case hostname == "":
		return "", errors.New("a service record key comes from a hostname, and this one is empty")
	case stray >= 0:
		return "", fmt.Errorf("a service record key comes from the bare host, and %q contains %q", hostname, hostname[stray])
	case len(rkey) > maxRkeyLength:
		return "", fmt.Errorf("a record key from %q is %d bytes, over the %d a repository allows", hostname, len(rkey), maxRkeyLength)
	default:
		return rkey, nil
	}
}

// same leeway the validator applies
const claimLeeway = 5 * time.Second

// a bad signature makes the validator purge the issuer and refetch it, so only one purge per window
const (
	purgeWindow  = time.Minute
	purgeTracked = 4096
)

// the validator resolves the issuer before it looks at exp or aud, so a dead token would cost a did fetch
func checkClaims(token, audience string, now time.Time) error {
	claims := jwt.MapClaims{}
	if _, _, err := jwt.NewParser().ParseUnverified(token, claims); err != nil {
		return err
	}
	exp, err := claims.GetExpirationTime()
	if err != nil || exp == nil {
		return errors.New("token has no usable exp")
	}
	if now.After(exp.Add(claimLeeway)) {
		return errors.New("token expired")
	}
	aud, err := claims.GetAudience()
	if err != nil || !slices.Contains(aud, audience) {
		return errors.New("token is meant for another audience")
	}
	return nil
}

type purgeLimited struct {
	identity.Directory
	mu     sync.Mutex
	recent *expirable.LRU[string, struct{}]
}

func (d *purgeLimited) Purge(ctx context.Context, id syntax.AtIdentifier) error {
	d.mu.Lock()
	seen := d.recent.Contains(id.String())
	if !seen {
		d.recent.Add(id.String(), struct{}{})
	}
	d.mu.Unlock()
	if seen {
		return nil
	}
	return d.Directory.Purge(ctx, id)
}

type ServiceAuth struct {
	logger      *slog.Logger
	dir         identity.Directory
	audienceDid string
}

func NewServiceAuth(logger *slog.Logger, dir identity.Directory, audienceDid string) *ServiceAuth {
	return &ServiceAuth{
		logger:      log.SubLogger(logger, "serviceauth"),
		dir:         &purgeLimited{Directory: dir, recent: expirable.NewLRU[string, struct{}](purgeTracked, nil, purgeWindow)},
		audienceDid: audienceDid,
	}
}

// Validate reports a failed lookup like a bad signature, so the lookup's error is kept on the side
type reportingDir struct {
	identity.Directory
	failed *error
}

func (d reportingDir) LookupDID(ctx context.Context, did syntax.DID) (*identity.Identity, error) {
	ident, err := d.Directory.LookupDID(ctx, did)
	if err != nil {
		*d.failed = err
	}
	return ident, err
}

func (sa *ServiceAuth) VerifyServiceAuth(next http.Handler) http.Handler {
	return http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		token := r.Header.Get("Authorization")
		token = strings.TrimPrefix(token, "Bearer ")

		lxm, err := syntax.ParseNSID(path.Base(r.URL.Path))
		if err != nil {
			sa.logger.Error("couldn't derive lexicon method from request path", "path", r.URL.Path, "err", err)
			writeError(w, xrpcerr.AuthError(err), http.StatusForbidden)
			return
		}

		if err := checkClaims(token, sa.audienceDid, time.Now()); err != nil {
			sa.logger.Debug("token rejected before resolving its issuer", "err", err)
			writeError(w, xrpcerr.AuthError(err), http.StatusForbidden)
			return
		}

		var lookupErr error
		s := auth.ServiceAuthValidator{
			Audience: sa.audienceDid,
			Dir:      reportingDir{sa.dir, &lookupErr},
		}

		did, err := s.Validate(r.Context(), token, &lxm)
		if err != nil && lookupErr != nil {
			// nothing was learned about the token, and a 4xx makes a knot drop its event
			sa.logger.Warn("couldn't resolve the issuer", "err", lookupErr)
			writeError(w, xrpcerr.GenericError(err), http.StatusServiceUnavailable)
			return
		}
		if err != nil {
			sa.logger.Error("signature verification failed", "err", err)
			writeError(w, xrpcerr.AuthError(err), http.StatusForbidden)
			return
		}

		sa.logger.Debug("valid signature", "did", did)

		ctx := context.WithValue(r.Context(), ActorDid, did)
		if controller, ok := controllerOf(token); ok {
			ctx = context.WithValue(ctx, ControllerDid, controller)
		}
		r = r.WithContext(ctx)

		next.ServeHTTP(w, r)
	})
}

func controllerOf(token string) (syntax.DID, bool) {
	parsed, _, err := jwt.NewParser(jwt.WithoutClaimsValidation()).ParseUnverified(token, jwt.MapClaims{})
	if err != nil {
		return "", false
	}
	act, ok := parsed.Claims.(jwt.MapClaims)["act"].(map[string]any)
	if !ok {
		return "", false
	}
	sub, ok := act["sub"].(string)
	if !ok {
		return "", false
	}
	did, err := syntax.ParseDID(sub)
	if err != nil {
		return "", false
	}
	return did, true
}

func Controller(r *http.Request) (syntax.DID, bool) {
	did, ok := r.Context().Value(ControllerDid).(syntax.DID)
	return did, ok
}

func Attribution(r *http.Request) (syntax.DID, bool) {
	if controller, ok := Controller(r); ok {
		return controller, true
	}
	did, ok := r.Context().Value(ActorDid).(syntax.DID)
	return did, ok
}

// this is slightly different from http_util::write_error to follow the spec:
//
// the json object returned must include an "error" and a "message"
func writeError(w http.ResponseWriter, e xrpcerr.XrpcError, status int) {
	w.Header().Set("Content-Type", "application/json")
	w.WriteHeader(status)
	json.NewEncoder(w).Encode(e)
}
