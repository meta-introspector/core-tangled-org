package xrpc

import (
	"database/sql"
	"errors"
	"net/http"

	db "tangled.org/core/deliberi/db"
	xrpcerr "tangled.org/core/xrpc/errors"
)

var errNoVerifiedPrimaryEmail = xrpcErrorTag("NoVerifiedPrimaryEmail", "the account has no verified primary email address")

func (x *Xrpc) AccountSubscribeNewsletter(w http.ResponseWriter, r *http.Request) {
	l := x.Logger.With("handler", "AccountSubscribeNewsletter")

	did, ok := actorDid(r)
	if !ok {
		writeError(w, xrpcerr.MissingActorDidError, http.StatusForbidden)
		return
	}

	primary, err := db.GetPrimaryEmail(x.DB, did)
	if err != nil {
		if errors.Is(err, sql.ErrNoRows) {
			writeError(w, errNoVerifiedPrimaryEmail, http.StatusBadRequest)
			return
		}
		l.Error("failed to get primary email", "err", err)
		writeError(w, errInternal, http.StatusInternalServerError)
		return
	}
	if !primary.Verified {
		writeError(w, errNoVerifiedPrimaryEmail, http.StatusBadRequest)
		return
	}

	if err := db.UpsertNewsletterPref(x.DB, did, db.NewsletterStatusSubscribed, primary.Address); err != nil {
		l.Error("failed to persist newsletter preference", "err", err)
		writeError(w, errInternal, http.StatusInternalServerError)
		return
	}

	go func() {
		if err := x.Sender.AddNewsletterContact(primary.Address); err != nil {
			l.Error("failed to add newsletter contact", "err", err)
		}
	}()

	w.WriteHeader(http.StatusOK)
}

func (x *Xrpc) AccountDismissNewsletter(w http.ResponseWriter, r *http.Request) {
	did, ok := actorDid(r)
	if !ok {
		writeError(w, xrpcerr.MissingActorDidError, http.StatusForbidden)
		return
	}

	if err := db.UpsertNewsletterPref(x.DB, did, db.NewsletterStatusDismissed, ""); err != nil {
		x.Logger.Error("failed to persist newsletter dismissal", "handler", "AccountDismissNewsletter", "err", err)
		writeError(w, errInternal, http.StatusInternalServerError)
		return
	}

	w.WriteHeader(http.StatusOK)
}
