package xrpc

import (
	"crypto/subtle"
	"encoding/json"
	"errors"
	"net/http"

	"github.com/bluesky-social/indigo/atproto/syntax"
	tangled "tangled.org/core/api/org_tangled"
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

var errMirrorAuth = xrpcErrorTag("Forbidden", "caller is not authorized")

func (x *Xrpc) allowMirror(w http.ResponseWriter, r *http.Request, enabled bool) bool {
	caller, ok := actorDid(r)
	if !ok || !enabled || x.Config.MirrorDid == "" {
		http.NotFound(w, r)
		return false
	}
	if caller != x.Config.MirrorDid {
		writeError(w, errMirrorAuth, http.StatusForbidden)
		return false
	}
	return true
}

func (x *Xrpc) confirmNotify(w http.ResponseWriter, r *http.Request) {
	if !x.allowMirror(w, r, x.NotifyToken != "") {
		return
	}
	var body tangled.SpaceConfirmNotify_Input
	if err := json.NewDecoder(http.MaxBytesReader(w, r.Body, 1024)).Decode(&body); err != nil || body.Challenge == "" || len(body.Challenge) > 128 {
		writeError(w, errBadRequestBody, http.StatusBadRequest)
		return
	}
	if subtle.ConstantTimeCompare([]byte(body.Token), []byte(x.NotifyToken)) != 1 {
		writeError(w, errMirrorAuth, http.StatusForbidden)
		return
	}
	x.writeJSON(w, tangled.SpaceConfirmNotify_Output{Challenge: body.Challenge})
}

func (x *Xrpc) spaceNotice(kind SpaceNoticeKind) http.HandlerFunc {
	return func(w http.ResponseWriter, r *http.Request) {
		if !x.allowMirror(w, r, x.SpaceNotices != nil) {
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
