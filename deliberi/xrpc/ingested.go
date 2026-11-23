package xrpc

import (
	"crypto/subtle"
	"database/sql"
	"errors"
	"net/http"
	"strings"

	db "tangled.org/core/deliberi/db"
)

type ingestedOutput struct {
	Rev string `json:"rev"`
	Cid string `json:"cid,omitempty"`
}

func (x *Xrpc) ingested(w http.ResponseWriter, r *http.Request) {
	w.Header().Set("Cache-Control", "no-store")
	token, ok := strings.CutPrefix(r.Header.Get("Authorization"), "Bearer ")
	if !ok || subtle.ConstantTimeCompare([]byte(token), []byte(x.Config.IngestedToken)) != 1 {
		writeError(w, xrpcErrorTag("AuthenticationRequired", "valid ingestion token required"), http.StatusUnauthorized)
		return
	}
	rev, cid, err := db.GetIngested(x.DB, r.URL.Query().Get("uri"))
	if errors.Is(err, sql.ErrNoRows) {
		writeError(w, xrpcErrorTag("NotIngested", "no record with that uri has been processed"), http.StatusNotFound)
		return
	}
	if err != nil {
		x.Logger.Error("failed to read ingested rev", "err", err)
		writeError(w, errInternal, http.StatusInternalServerError)
		return
	}
	x.writeJSON(w, ingestedOutput{Rev: rev, Cid: cid})
}
