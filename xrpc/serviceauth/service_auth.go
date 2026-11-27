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
	controllerDid contextKey = "ControllerDid"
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

const claimLeeway = 5 * time.Second

// a bad signature makes the validator drop the issuer's cached keys and refetch, which needs a cap
const (
	purgeWindow    = time.Minute
	purgeTracked   = 4096
	refreshTimeout = 30 * time.Second
)

// runs before the validator, otherwise junk tokens cost a did lookup
func matchingAudience(token string, audiences []string, now time.Time) (string, error) {
	claims := jwt.MapClaims{}
	if _, _, err := jwt.NewParser().ParseUnverified(token, claims); err != nil {
		return "", err
	}
	exp, err := claims.GetExpirationTime()
	if err != nil || exp == nil {
		return "", errors.New("token has no usable exp")
	}
	if now.After(exp.Add(claimLeeway)) {
		return "", errors.New("token expired")
	}
	aud, err := claims.GetAudience()
	if err == nil {
		for _, audience := range audiences {
			if slices.Contains(aud, audience) {
				return audience, nil
			}
		}
	}
	return "", errors.New("token is meant for another audience")
}

type purgeLimited struct {
	identity.Directory
	mu     sync.Mutex
	recent *expirable.LRU[string, struct{}]
}

func (d *purgeLimited) Purge(ctx context.Context, id syntax.AtIdentifier) error {
	if !d.due(id) {
		return nil
	}
	return d.Directory.Purge(ctx, id)
}

func (d *purgeLimited) due(id syntax.AtIdentifier) bool {
	d.mu.Lock()
	defer d.mu.Unlock()
	if d.recent.Contains(id.String()) {
		return false
	}
	d.recent.Add(id.String(), struct{}{})
	return true
}

func (d *purgeLimited) refreshLater(did syntax.DID) {
	if !d.due(did.AtIdentifier()) {
		return
	}
	go func() {
		ctx, cancel := context.WithTimeout(context.Background(), refreshTimeout)
		defer cancel()
		d.Directory.Purge(ctx, did.AtIdentifier())
		d.Directory.LookupDID(ctx, did)
	}()
}

// a done context only gets the cache's answer, never the network.
// Validate's retry after a bad signature gets the keys it saw first, not the refreshed ones
type heldOnly struct {
	*purgeLimited
	seen *identity.Identity
}

func (d *heldOnly) LookupDID(ctx context.Context, did syntax.DID) (*identity.Identity, error) {
	if d.seen != nil && d.seen.DID == did {
		return d.seen, nil
	}
	done, cancel := context.WithCancel(context.WithoutCancel(ctx))
	cancel()
	ident, err := d.purgeLimited.LookupDID(done, did)
	if err != nil {
		d.refreshLater(did)
		return nil, err
	}
	d.seen = ident
	return ident, nil
}

func (d *heldOnly) Purge(_ context.Context, id syntax.AtIdentifier) error {
	if did, err := id.AsDID(); err == nil {
		d.refreshLater(did)
	}
	return nil
}

type ServiceAuth struct {
	logger    *slog.Logger
	dir       *purgeLimited
	audiences []string
}

func NewServiceAuth(logger *slog.Logger, dir identity.Directory, audienceDid string, additionalAudiences ...string) *ServiceAuth {
	return &ServiceAuth{
		logger:    log.SubLogger(logger, "serviceauth"),
		dir:       &purgeLimited{Directory: dir, recent: expirable.NewLRU[string, struct{}](purgeTracked, nil, purgeWindow)},
		audiences: append([]string{audienceDid}, additionalAudiences...),
	}
}

// keep the real error here, Validate turns lookup failures into bad signatures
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

var ErrIssuerUnreachable = errors.New("couldn't resolve the token's issuer")

func (sa *ServiceAuth) Verify(ctx context.Context, token string, lxm syntax.NSID) (syntax.DID, error) {
	audience, err := matchingAudience(token, sa.audiences, time.Now())
	if err != nil {
		sa.logger.Debug("token rejected before resolving its issuer", "err", err)
		return "", err
	}

	var lookupErr error
	s := auth.ServiceAuthValidator{
		Audience: audience,
		Dir:      reportingDir{sa.dir, &lookupErr},
	}
	did, err := s.Validate(ctx, token, &lxm)
	if err != nil && lookupErr != nil {
		sa.logger.Warn("couldn't resolve the issuer", "err", lookupErr)
		return "", fmt.Errorf("%w: %w", ErrIssuerUnreachable, err)
	}
	if err != nil {
		sa.logger.Error("signature verification failed", "err", err)
		return "", err
	}
	sa.logger.Debug("valid signature", "did", did)
	return did, nil
}

// checks cached keys only because network lookups leak whether the issuer exists. dir must cache
// in memory, and misses or bad signatures refresh in the background
func (sa *ServiceAuth) VerifyHeld(ctx context.Context, token string, lxm syntax.NSID) (syntax.DID, error) {
	audience, err := matchingAudience(token, sa.audiences, time.Now())
	if err != nil {
		return "", err
	}
	s := auth.ServiceAuthValidator{Audience: audience, Dir: &heldOnly{purgeLimited: sa.dir}}
	return s.Validate(ctx, token, &lxm)
}

type Verified struct {
	issuer, controller, audience syntax.DID
	method                       syntax.NSID
	until                        time.Time
}

func (t Verified) Issuer() syntax.DID     { return t.issuer }
func (t Verified) Controller() syntax.DID { return t.controller }
func (t Verified) Audience() syntax.DID   { return t.audience }
func (t Verified) Method() syntax.NSID    { return t.method }
func (t Verified) ExpiresAt() time.Time   { return t.until }

type verifiedKey struct{}

func VerifiedFromContext(ctx context.Context) Verified {
	verified, _ := ctx.Value(verifiedKey{}).(Verified)
	return verified
}

func (sa *ServiceAuth) verifiedToken(token string, issuer syntax.DID, lxm syntax.NSID) (Verified, error) {
	audience, err := matchingAudience(token, sa.audiences, time.Now())
	if err != nil {
		return Verified{}, err
	}
	claims := jwt.MapClaims{}
	if _, _, err := jwt.NewParser().ParseUnverified(token, claims); err != nil {
		return Verified{}, err
	}
	exp, err := claims.GetExpirationTime()
	if err != nil || exp == nil {
		return Verified{}, errors.New("token has no usable exp")
	}
	controller, _ := controllerOf(token)
	return Verified{issuer: issuer, controller: controller, audience: syntax.DID(audience), method: lxm, until: exp.Time}, nil
}

func (sa *ServiceAuth) VerifyHeldToken(ctx context.Context, token string, lxm syntax.NSID) (Verified, error) {
	issuer, err := sa.VerifyHeld(ctx, token, lxm)
	if err != nil {
		return Verified{}, err
	}
	return sa.verifiedToken(token, issuer, lxm)
}

func (sa *ServiceAuth) VerifyHeldController(ctx context.Context, token string, lxm syntax.NSID) (issuer, controller syntax.DID, err error) {
	issuer, err = sa.VerifyHeld(ctx, token, lxm)
	if err != nil {
		return "", "", err
	}
	controller, _ = controllerOf(token)
	return issuer, controller, nil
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

		did, err := sa.Verify(r.Context(), token, lxm)
		switch {
		case errors.Is(err, ErrIssuerUnreachable):
			// a 4xx makes the knot drop the event, a failed lookup gets a 503 instead
			writeError(w, xrpcerr.GenericError(err), http.StatusServiceUnavailable)
			return
		case err != nil:
			writeError(w, xrpcerr.AuthError(err), http.StatusForbidden)
			return
		}

		verified, err := sa.verifiedToken(token, did, lxm)
		if err != nil {
			writeError(w, xrpcerr.AuthError(err), http.StatusForbidden)
			return
		}
		ctx := context.WithValue(r.Context(), ActorDid, did)
		ctx = context.WithValue(ctx, verifiedKey{}, verified)
		if verified.controller != "" {
			ctx = context.WithValue(ctx, controllerDid, verified.controller)
		}
		next.ServeHTTP(w, r.WithContext(ctx))
	})
}

// unverified, only good for turning tokens away
func ClaimedIssuer(token string) (syntax.DID, bool) {
	claims := jwt.MapClaims{}
	if _, _, err := jwt.NewParser().ParseUnverified(token, claims); err != nil {
		return "", false
	}
	iss, err := claims.GetIssuer()
	if err != nil {
		return "", false
	}
	did, err := syntax.ParseDID(iss)
	return did, err == nil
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
	sub, _ := act["sub"].(string)
	did, err := syntax.ParseDID(sub)
	return did, err == nil
}

// act is only the issuer's word for who's acting, believed when the repo itself signed the token
func Attribution(r *http.Request, repo syntax.DID) (syntax.DID, bool) {
	issuer, ok := r.Context().Value(ActorDid).(syntax.DID)
	if !ok {
		return "", false
	}
	if controller, ok := r.Context().Value(controllerDid).(syntax.DID); ok && issuer == repo {
		return controller, true
	}
	return issuer, true
}

// this is slightly different from http_util::write_error to follow the spec:
//
// the json object returned must include an "error" and a "message"
func writeError(w http.ResponseWriter, e xrpcerr.XrpcError, status int) {
	w.Header().Set("Content-Type", "application/json")
	w.WriteHeader(status)
	json.NewEncoder(w).Encode(e)
}
