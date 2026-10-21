package xrpc

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"net/http"
	"strings"

	"github.com/bluesky-social/indigo/atproto/syntax"
	"tangled.org/core/api/org_tangled"
	"tangled.org/core/spindle/db"
	"tangled.org/core/spindle/quota"
	xrpcerr "tangled.org/core/xrpc/errors"
)

func (x *Xrpc) checkAdmin(r *http.Request) (syntax.DID, *xrpcerr.XrpcError, int) {
	actorDid, ok := r.Context().Value(ActorDid).(syntax.DID)
	if !ok {
		err := xrpcerr.MissingActorDidError
		return "", &err, http.StatusUnauthorized
	}

	if !x.Config.Server.IsAdmin(actorDid.String()) {
		x.Logger.ErrorContext(r.Context(), "insufficient permissions", "did", actorDid.String())
		errObj := xrpcerr.AccessControlError(actorDid.String())
		return "", &errObj, http.StatusUnauthorized
	}

	return actorDid, nil, 0
}

func (x *Xrpc) getQuotaStore() (quota.Store, error) {
	if x.QuotaStore != nil {
		return x.QuotaStore, nil
	}
	if x.Db != nil {
		return db.NewQuotaStore(x.Db, quota.Defaults{}), nil
	}
	return nil, errors.New("quota store unavailable")
}

func (x *Xrpc) SetLimit(w http.ResponseWriter, r *http.Request) {
	l := x.Logger
	fail := func(e xrpcerr.XrpcError, status int) {
		l.ErrorContext(r.Context(), "quota set limit failed", "kind", e.Tag, "error", e.Message)
		writeError(w, e, status)
	}

	if _, errObj, status := x.checkAdmin(r); errObj != nil {
		fail(*errObj, status)
		return
	}

	var data org_tangled.TempSpindleQuotaSet_Input
	if err := json.NewDecoder(r.Body).Decode(&data); err != nil {
		fail(xrpcerr.GenericError(err), http.StatusBadRequest)
		return
	}

	if _, err := syntax.ParseDID(data.Did); err != nil {
		fail(xrpcerr.GenericError(fmt.Errorf("invalid DID: %s", data.Did)), http.StatusBadRequest)
		return
	}

	if err := quota.ValidateOverride(data.Did, data.Resource); err != nil {
		fail(xrpcerr.GenericError(err), http.StatusBadRequest)
		return
	}

	hasLimit := data.Limit != nil
	hasUnlimited := data.Unlimited != nil && *data.Unlimited

	if !hasLimit && !hasUnlimited {
		fail(xrpcerr.GenericError(errors.New("must specify either limit or unlimited")), http.StatusBadRequest)
		return
	}
	if hasLimit && hasUnlimited {
		fail(xrpcerr.GenericError(errors.New("cannot specify both limit and unlimited")), http.StatusBadRequest)
		return
	}

	var limitVal int64 = -1
	if hasLimit {
		limitInt := *data.Limit
		if limitInt <= 0 {
			fail(xrpcerr.GenericError(fmt.Errorf("limit must be positive: %d", limitInt)), http.StatusBadRequest)
			return
		}
		limitVal = limitInt
	}

	qs, err := x.getQuotaStore()
	if err != nil {
		fail(xrpcerr.GenericError(err), http.StatusInternalServerError)
		return
	}

	if err := qs.SetLimit(r.Context(), data.Did, data.Resource, limitVal); err != nil {
		fail(xrpcerr.GenericError(err), http.StatusInternalServerError)
		return
	}

	w.WriteHeader(http.StatusOK)
}

func (x *Xrpc) UnsetLimit(w http.ResponseWriter, r *http.Request) {
	l := x.Logger
	fail := func(e xrpcerr.XrpcError, status int) {
		l.ErrorContext(r.Context(), "quota unset limit failed", "kind", e.Tag, "error", e.Message)
		writeError(w, e, status)
	}

	if _, errObj, status := x.checkAdmin(r); errObj != nil {
		fail(*errObj, status)
		return
	}

	var data org_tangled.TempSpindleQuotaUnset_Input
	if err := json.NewDecoder(r.Body).Decode(&data); err != nil {
		fail(xrpcerr.GenericError(err), http.StatusBadRequest)
		return
	}

	if _, err := syntax.ParseDID(data.Did); err != nil {
		fail(xrpcerr.GenericError(fmt.Errorf("invalid DID: %s", data.Did)), http.StatusBadRequest)
		return
	}

	if err := quota.ValidateOverride(data.Did, data.Resource); err != nil {
		fail(xrpcerr.GenericError(err), http.StatusBadRequest)
		return
	}

	qs, err := x.getQuotaStore()
	if err != nil {
		fail(xrpcerr.GenericError(err), http.StatusInternalServerError)
		return
	}

	if err := qs.UnsetLimit(r.Context(), data.Did, data.Resource); err != nil {
		fail(xrpcerr.GenericError(err), http.StatusInternalServerError)
		return
	}

	w.WriteHeader(http.StatusOK)
}

func (x *Xrpc) GetLimit(w http.ResponseWriter, r *http.Request) {
	l := x.Logger
	fail := func(e xrpcerr.XrpcError, status int) {
		l.ErrorContext(r.Context(), "quota get limit failed", "kind", e.Tag, "error", e.Message)
		writeError(w, e, status)
	}

	if _, errObj, status := x.checkAdmin(r); errObj != nil {
		fail(*errObj, status)
		return
	}

	did := r.URL.Query().Get("did")
	resource := r.URL.Query().Get("resource")
	if err := quota.ValidateOverride(did, resource); err != nil {
		fail(xrpcerr.GenericError(err), http.StatusBadRequest)
		return
	}

	qs, err := x.getQuotaStore()
	if err != nil {
		fail(xrpcerr.GenericError(err), http.StatusInternalServerError)
		return
	}

	lim, err := qs.GetLimit(r.Context(), did, resource)
	if err != nil {
		fail(xrpcerr.GenericError(err), http.StatusInternalServerError)
		return
	}
	if lim == nil {
		fail(xrpcerr.NewXrpcError(
			xrpcerr.WithTag("LimitNotFound"),
			xrpcerr.WithMessage("no override set for this did and resource"),
		), http.StatusNotFound)
		return
	}

	out := org_tangled.TempSpindleQuotaGet_Output{
		Limit: &org_tangled.TempSpindleQuotaDefs_Limit{
			Did:      lim.DID,
			Resource: lim.Resource,
			Limit:    lim.Limit,
		},
	}

	if err := writeJson(w, http.StatusOK, out); err != nil {
		fail(xrpcerr.GenericError(err), http.StatusInternalServerError)
		return
	}
}

func (x *Xrpc) ListLimits(w http.ResponseWriter, r *http.Request) {
	l := x.Logger
	fail := func(e xrpcerr.XrpcError, status int) {
		l.ErrorContext(r.Context(), "quota list limits failed", "kind", e.Tag, "error", e.Message)
		writeError(w, e, status)
	}

	if _, errObj, status := x.checkAdmin(r); errObj != nil {
		fail(*errObj, status)
		return
	}

	qs, err := x.getQuotaStore()
	if err != nil {
		fail(xrpcerr.GenericError(err), http.StatusInternalServerError)
		return
	}

	limits, err := qs.ListLimits(r.Context())
	if err != nil {
		fail(xrpcerr.GenericError(err), http.StatusInternalServerError)
		return
	}

	out := org_tangled.TempSpindleQuotaList_Output{
		Limits: make([]*org_tangled.TempSpindleQuotaDefs_Limit, 0, len(limits)),
	}
	for _, lim := range limits {
		out.Limits = append(out.Limits, &org_tangled.TempSpindleQuotaDefs_Limit{
			Did:      lim.DID,
			Resource: lim.Resource,
			Limit:    lim.Limit,
		})
	}

	if err := writeJson(w, http.StatusOK, out); err != nil {
		fail(xrpcerr.GenericError(err), http.StatusInternalServerError)
		return
	}
}

const maxReleaseNars = 1000

type nixObjectReleaser interface {
	ReleaseNixObjects(ctx context.Context, keys []string) (released, bytes int64, unmatched []string, err error)
}

func narKey(input string) string {
	if strings.Contains(input, "/") {
		return input
	}
	return "nar/" + input
}

func (x *Xrpc) ReleaseNars(w http.ResponseWriter, r *http.Request) {
	l := x.Logger
	fail := func(e xrpcerr.XrpcError, status int) {
		l.ErrorContext(r.Context(), "quota release nars failed", "kind", e.Tag, "error", e.Message)
		writeError(w, e, status)
	}

	if _, errObj, status := x.checkAdmin(r); errObj != nil {
		fail(*errObj, status)
		return
	}

	var data org_tangled.TempSpindleQuotaReleaseNars_Input
	if err := json.NewDecoder(http.MaxBytesReader(w, r.Body, 1<<20)).Decode(&data); err != nil {
		fail(xrpcerr.GenericError(err), http.StatusBadRequest)
		return
	}
	if len(data.Nars) == 0 || len(data.Nars) > maxReleaseNars {
		fail(xrpcerr.GenericError(fmt.Errorf("nars must hold 1 to %d entries", maxReleaseNars)), http.StatusBadRequest)
		return
	}
	keys := make([]string, 0, len(data.Nars))
	for _, nar := range data.Nars {
		if nar == "" || len(nar) > 512 {
			fail(xrpcerr.GenericError(errors.New("every nar must be 1 to 512 characters")), http.StatusBadRequest)
			return
		}
		keys = append(keys, narKey(nar))
	}

	qs, err := x.getQuotaStore()
	if err != nil {
		fail(xrpcerr.GenericError(err), http.StatusInternalServerError)
		return
	}
	releaser, ok := qs.(nixObjectReleaser)
	if !ok {
		fail(xrpcerr.GenericError(errors.New("this quota store can't release nars")), http.StatusInternalServerError)
		return
	}
	released, bytes, unmatched, err := releaser.ReleaseNixObjects(r.Context(), keys)
	if err != nil {
		fail(xrpcerr.GenericError(err), http.StatusInternalServerError)
		return
	}

	out := org_tangled.TempSpindleQuotaReleaseNars_Output{Released: released, Bytes: bytes, Unmatched: unmatched}
	if out.Unmatched == nil {
		out.Unmatched = []string{}
	}
	if err := writeJson(w, http.StatusOK, out); err != nil {
		fail(xrpcerr.GenericError(err), http.StatusInternalServerError)
	}
}

func (x *Xrpc) GetUsage(w http.ResponseWriter, r *http.Request) {
	l := x.Logger
	fail := func(e xrpcerr.XrpcError, status int) {
		l.ErrorContext(r.Context(), "quota usage failed", "kind", e.Tag, "error", e.Message)
		writeError(w, e, status)
	}

	if _, errObj, status := x.checkAdmin(r); errObj != nil {
		fail(*errObj, status)
		return
	}

	scopeFilter := r.URL.Query().Get("scope")
	didFilter := r.URL.Query().Get("did")

	if scopeFilter != "" && scopeFilter != string(quota.ScopeUser) && scopeFilter != string(quota.ScopeRepo) {
		fail(xrpcerr.GenericError(fmt.Errorf("invalid scope: %s", scopeFilter)), http.StatusBadRequest)
		return
	}
	if didFilter != "" {
		if _, err := syntax.ParseDID(didFilter); err != nil {
			fail(xrpcerr.GenericError(fmt.Errorf("invalid DID: %s", didFilter)), http.StatusBadRequest)
			return
		}
	}

	qs, err := x.getQuotaStore()
	if err != nil {
		fail(xrpcerr.GenericError(err), http.StatusInternalServerError)
		return
	}

	usages, err := qs.ListUsage(r.Context())
	if err != nil {
		fail(xrpcerr.GenericError(err), http.StatusInternalServerError)
		return
	}

	out := org_tangled.TempSpindleQuotaUsage_Output{
		Usages: make([]*org_tangled.TempSpindleQuotaDefs_Usage, 0),
	}
	for _, u := range usages {
		if scopeFilter != "" && string(u.Scope) != scopeFilter {
			continue
		}
		if didFilter != "" && u.DID != didFilter {
			continue
		}
		out.Usages = append(out.Usages, &org_tangled.TempSpindleQuotaDefs_Usage{
			Scope:    string(u.Scope),
			Did:      u.DID,
			Resource: u.Resource,
			Used:     u.Used,
		})
	}

	if err := writeJson(w, http.StatusOK, out); err != nil {
		fail(xrpcerr.GenericError(err), http.StatusInternalServerError)
		return
	}
}
