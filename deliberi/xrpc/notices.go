package xrpc

import (
	"encoding/json"
	"errors"
	"net/http"

	"github.com/bluesky-social/indigo/atproto/syntax"
	xrpcerr "tangled.org/core/xrpc/errors"
	"tangled.org/core/xrpc/serviceauth"
)

// notifyWrite bodies carry commit blocks too
const noticeLimit = 2 << 20

type SpaceNoticeKind int

const (
	SpaceChanged SpaceNoticeKind = iota
	SpaceLapsed
	SpaceDeleted
)

type SpaceNotice struct {
	Kind   SpaceNoticeKind
	Spaces []syntax.DID
}

func (x *Xrpc) spaceNotice(kind SpaceNoticeKind) http.HandlerFunc {
	return func(w http.ResponseWriter, r *http.Request) {
		caller, ok := actorDid(r)
		if !ok || x.SpaceNotices == nil || x.Config.MirrorDid == "" {
			http.NotFound(w, r)
			return
		}
		if caller != x.Config.MirrorDid {
			writeError(w, xrpcErrorTag("Forbidden", "caller is not authorized"), http.StatusForbidden)
			return
		}

		if err := x.noticeReplay.Claim(r); err != nil {
			if errors.Is(err, serviceauth.ErrReplayGuardFull) {
				writeError(w, errUpstream, http.StatusServiceUnavailable)
			} else {
				writeError(w, xrpcerr.AuthError(err), http.StatusForbidden)
			}
			return
		}

		var body struct {
			Space  string   `json:"space"`
			Spaces []string `json:"spaces"`
		}
		if err := json.NewDecoder(http.MaxBytesReader(w, r.Body, noticeLimit)).Decode(&body); err != nil {
			writeError(w, errBadRequestBody, http.StatusBadRequest)
			return
		}

		var spaces []syntax.DID
		for _, named := range append(body.Spaces, body.Space) {
			if did, err := syntax.ParseDID(named); err == nil {
				spaces = append(spaces, did)
			}
		}
		if len(spaces) > 0 {
			select {
			case x.SpaceNotices <- SpaceNotice{Kind: kind, Spaces: spaces}:
			default:
				// 502 fails the mirror's push, making the knot retry lease notices next sweep
				writeError(w, errUpstream, http.StatusBadGateway)
				return
			}
		}
		x.writeJSON(w, struct{}{})
	}
}
