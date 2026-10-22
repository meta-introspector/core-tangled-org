package xrpc

import (
	"database/sql"
	"errors"
	"net/http"

	db "tangled.org/core/deliberi/db"
)

type ingestedOutput struct {
	Rev string `json:"rev"`
	Cid string `json:"cid,omitempty"`
}

// e2e uses this to prove a notice was never made
// only mounted in dev, it exposes ingest internals
func (x *Xrpc) ingested(w http.ResponseWriter, r *http.Request) {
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
