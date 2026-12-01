package xrpc

import (
	"net/http"
	"slices"
	"strings"

	"github.com/bluesky-social/indigo/atproto/syntax"
	"github.com/gorilla/websocket"
	"tangled.org/core/spindle/internal/repoaccess"
	"tangled.org/core/xrpc/serviceauth"
)

const TokenProtocol = "tangled.token"

func (x *Xrpc) readGrant(w http.ResponseWriter, r *http.Request, method syntax.NSID) (repoaccess.ReadGrant, bool) {
	w.Header().Set("Cache-Control", "private, no-store")
	did, xerr, ok := repoDidOf(r.URL.Query().Get("repo"))
	if !ok {
		writeRepoRequestError(w, xerr)
		return repoaccess.ReadGrant{}, false
	}
	var verified serviceauth.Verified
	if token := tokenOf(r); token != "" && x.ServiceAuth != nil {
		verified, _ = x.ServiceAuth.VerifyHeldToken(r.Context(), token, method)
	}
	g, err := x.Access.Read(r.Context(), did, repoaccess.VerifiedPrincipal(verified), method)
	if err != nil {
		writeRepoAccessError(w, err)
		return repoaccess.ReadGrant{}, false
	}
	return g, true
}

func tokenOf(r *http.Request) string {
	if token, ok := strings.CutPrefix(r.Header.Get("Authorization"), "Bearer "); ok && token != "" {
		return token
	}
	offered := websocket.Subprotocols(r)
	if i := slices.Index(offered, TokenProtocol); i >= 0 && i+1 < len(offered) {
		return offered[i+1]
	}
	return ""
}
