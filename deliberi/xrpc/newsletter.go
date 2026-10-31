package xrpc

import (
	"database/sql"
	"encoding/json"
	"errors"
	"net/http"

	tangled "tangled.org/core/api/org_tangled"
	db "tangled.org/core/deliberi/db"
	appviewemail "tangled.org/core/deliberi/email"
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

func (x *Xrpc) AccountGetNewsletterPreference(w http.ResponseWriter, r *http.Request) {
	did, ok := actorDid(r)
	if !ok {
		writeError(w, xrpcerr.MissingActorDidError, http.StatusForbidden)
		return
	}

	status, err := db.GetNewsletterStatus(x.DB, did)
	if err != nil {
		x.Logger.Error("failed to get newsletter preference", "handler", "AccountGetNewsletterPreference", "err", err)
		writeError(w, errInternal, http.StatusInternalServerError)
		return
	}

	out := &tangled.TempAccountGetNewsletterPreference_Output{}
	if status != "" {
		out.Status = &status
	}
	x.writeJSON(w, out)
}

// open to anonymous visitors, like the appview's form; nothing is stored, the
// contact lives only in resend
func (x *Xrpc) NewsletterSignup(w http.ResponseWriter, r *http.Request) {
	var input tangled.TempNewsletterSignup_Input
	if err := json.NewDecoder(r.Body).Decode(&input); err != nil {
		writeError(w, errBadRequestBody, http.StatusBadRequest)
		return
	}
	addr := canonicalEmail(input.Email)
	if !appviewemail.IsValidEmail(addr) {
		writeError(w, xrpcErrorTag("InvalidEmail", "invalid email address"), http.StatusBadRequest)
		return
	}

	go func() {
		if err := x.Sender.AddNewsletterContact(addr); err != nil {
			x.Logger.Error("failed to add newsletter contact", "handler", "NewsletterSignup", "err", err)
		}
	}()

	w.WriteHeader(http.StatusOK)
}
