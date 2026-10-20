package xrpc

import (
	"crypto/rand"
	"encoding/hex"
	"encoding/json"
	"errors"
	"net/http"
	"time"

	"github.com/bluesky-social/indigo/atproto/syntax"
	"tangled.org/core/api/org_tangled"
	"tangled.org/core/spindle/db"
	xrpcerr "tangled.org/core/xrpc/errors"
)

const (
	inviteTTL       = 2 * 24 * time.Hour
	inviteCodeBytes = 16
)

func (x *Xrpc) now() time.Time {
	if x.Now != nil {
		return x.Now()
	}
	return time.Now()
}

// useCount and forAccount in the input are ignored, a code is always single use
func (x *Xrpc) CreateInviteCode(w http.ResponseWriter, r *http.Request) {
	admin, errObj, status := x.checkAdmin(r)
	if errObj != nil {
		writeError(w, *errObj, status)
		return
	}

	raw := make([]byte, inviteCodeBytes)
	if _, err := rand.Read(raw); err != nil {
		writeError(w, xrpcerr.GenericError(err), http.StatusInternalServerError)
		return
	}
	code := hex.EncodeToString(raw)
	now := x.now()
	expires := now.Add(inviteTTL)
	if err := x.Db.PutInvite(code, admin, now, expires); err != nil {
		writeError(w, xrpcerr.GenericError(err), http.StatusInternalServerError)
		return
	}
	x.Logger.InfoContext(r.Context(), "Minted an invite code.", "by", admin, "expiresAt", expires)

	// no url, spindle has no invite page to link to
	x.writeResponse(w, r, http.StatusOK, map[string]string{
		"code":      code,
		"expiresAt": expires.UTC().Format(time.RFC3339),
	})
}

func (x *Xrpc) RedeemInviteCode(w http.ResponseWriter, r *http.Request) {
	actor, ok := r.Context().Value(ActorDid).(syntax.DID)
	if !ok {
		writeError(w, xrpcerr.MissingActorDidError, http.StatusUnauthorized)
		return
	}
	var input org_tangled.TempServerRedeemInviteCode_Input
	if err := json.NewDecoder(r.Body).Decode(&input); err != nil {
		writeError(w, invalidRequest(err), http.StatusBadRequest)
		return
	}

	err := x.Db.RedeemInvite(input.Code, actor, x.now())
	switch {
	case errors.Is(err, db.ErrInviteNotFound):
		writeError(w, xrpcerr.NewXrpcError(
			xrpcerr.WithTag("InviteNotFound"),
			xrpcerr.WithMessage("this invite code is unknown, already spent, or expired"),
		), http.StatusBadRequest)
		return
	case errors.Is(err, db.ErrInviteBanned):
		writeError(w, xrpcerr.AccessControlError(actor.String()), http.StatusForbidden)
		return
	case err != nil:
		writeError(w, xrpcerr.GenericError(err), http.StatusInternalServerError)
		return
	}
	x.allowListChanged(r.Context(), actor, trackAllowed, "added")
	w.WriteHeader(http.StatusOK)
}
