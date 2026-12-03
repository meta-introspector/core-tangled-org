package xrpc

import (
	"crypto/rand"
	"database/sql"
	"encoding/hex"
	"encoding/json"
	"errors"
	"net/http"
	"strings"

	tangled "tangled.org/core/api/org_tangled"
	db "tangled.org/core/deliberi/db"
	appviewemail "tangled.org/core/deliberi/email"
	"tangled.org/core/deliberi/emailtemplate"
	"tangled.org/core/deliberi/mailer"
	xrpcerr "tangled.org/core/xrpc/errors"
)

func (x *Xrpc) AccountListEmails(w http.ResponseWriter, r *http.Request) {
	l := x.Logger.With("handler", "AccountListEmails")

	did, ok := actorDid(r)
	if !ok {
		writeError(w, xrpcerr.MissingActorDidError, http.StatusForbidden)
		return
	}

	emails, err := db.GetAllEmails(x.DB, did)
	if err != nil {
		l.Error("failed to get emails", "err", err)
		writeError(w, errInternal, http.StatusInternalServerError)
		return
	}

	items := make([]*tangled.TempAccountListEmails_Email, 0, len(emails))
	for _, e := range emails {
		items = append(items, &tangled.TempAccountListEmails_Email{
			Address:   e.Address,
			Verified:  e.Verified,
			Primary:   e.Primary,
			CreatedAt: e.CreatedAt.UTC().Format(timeFormat),
		})
	}

	x.writeJSON(w, &tangled.TempAccountListEmails_Output{Emails: items})
}

func (x *Xrpc) AccountDeleteEmail(w http.ResponseWriter, r *http.Request) {
	l := x.Logger.With("handler", "AccountDeleteEmail")

	did, ok := actorDid(r)
	if !ok {
		writeError(w, xrpcerr.MissingActorDidError, http.StatusForbidden)
		return
	}

	var input tangled.TempAccountDeleteEmail_Input
	if err := json.NewDecoder(r.Body).Decode(&input); err != nil {
		writeError(w, errBadRequestBody, http.StatusBadRequest)
		return
	}
	addr := canonicalEmail(input.Email)

	existing, err := db.GetEmail(x.DB, did, addr)
	if err != nil {
		if errors.Is(err, sql.ErrNoRows) {
			writeError(w, xrpcErrorTag("EmailNotFound", "the email address is not associated with this account"), http.StatusNotFound)
			return
		}
		l.Error("failed to get email", "err", err)
		writeError(w, errInternal, http.StatusInternalServerError)
		return
	}
	if existing.Primary {
		writeError(w, xrpcErrorTag("CannotDeletePrimary", "the primary email address cannot be deleted; set another address as primary first"), http.StatusBadRequest)
		return
	}

	if err := db.DeleteEmail(x.DB, did, addr); err != nil {
		l.Error("failed to delete email", "err", err)
		writeError(w, errInternal, http.StatusInternalServerError)
		return
	}

	if x.KV != nil {
		x.KV.DeleteEmailKey(addr)
	}

	w.WriteHeader(http.StatusOK)
}

func (x *Xrpc) AccountSetPrimaryEmail(w http.ResponseWriter, r *http.Request) {
	l := x.Logger.With("handler", "AccountSetPrimaryEmail")

	did, ok := actorDid(r)
	if !ok {
		writeError(w, xrpcerr.MissingActorDidError, http.StatusForbidden)
		return
	}

	var input tangled.TempAccountSetPrimaryEmail_Input
	if err := json.NewDecoder(r.Body).Decode(&input); err != nil {
		writeError(w, errBadRequestBody, http.StatusBadRequest)
		return
	}
	addr := canonicalEmail(input.Email)

	existing, err := db.GetEmail(x.DB, did, addr)
	if err != nil {
		if errors.Is(err, sql.ErrNoRows) {
			writeError(w, xrpcErrorTag("EmailNotFound", "the email address is not associated with this account"), http.StatusNotFound)
			return
		}
		l.Error("failed to get email", "err", err)
		writeError(w, errInternal, http.StatusInternalServerError)
		return
	}
	if !existing.Verified {
		writeError(w, xrpcErrorTag("EmailNotVerified", "the email address must be verified before it can be made primary"), http.StatusBadRequest)
		return
	}

	revertPds, err := x.syncPdsEmail(did, addr)
	if err != nil {
		l.Error("failed to update PDS email", "err", err, "did", did)
		writeError(w, errUpstream, http.StatusBadGateway)
		return
	}

	if err := db.MakeEmailPrimary(x.DB, did, addr); err != nil {
		revertPds()
		l.Error("failed to set primary email", "err", err)
		writeError(w, errInternal, http.StatusInternalServerError)
		return
	}

	if x.KV != nil {
		x.KV.PutEmailDid(addr, did)
		x.KV.SetPrimaryEmail(did, addr)
	}

	w.WriteHeader(http.StatusOK)
}

func canonicalEmail(input string) string {
	return strings.ToLower(strings.TrimSpace(input))
}

func generateVerificationToken() (string, error) {
	b := make([]byte, 32)
	if _, err := rand.Read(b); err != nil {
		return "", err
	}
	return hex.EncodeToString(b), nil
}

func (x *Xrpc) verifyLink(token string) string {
	return strings.TrimSuffix(x.Config.BaseURL, "/") + "/verify/email?token=" + token
}

func (x *Xrpc) AccountAddEmail(w http.ResponseWriter, r *http.Request) {
	l := x.Logger.With("handler", "AccountAddEmail")

	did, ok := actorDid(r)
	if !ok {
		writeError(w, xrpcerr.MissingActorDidError, http.StatusForbidden)
		return
	}

	var input tangled.TempAccountAddEmail_Input
	if err := json.NewDecoder(r.Body).Decode(&input); err != nil {
		writeError(w, errBadRequestBody, http.StatusBadRequest)
		return
	}
	addr := canonicalEmail(input.Email)

	if !appviewemail.IsValidEmail(addr) {
		writeError(w, xrpcErrorTag("InvalidEmail", "invalid email address"), http.StatusBadRequest)
		return
	}

	token, err := generateVerificationToken()
	if err != nil {
		l.Error("failed to generate verification token", "err", err)
		writeError(w, errInternal, http.StatusInternalServerError)
		return
	}

	existsAtAll, err := db.CheckEmailExistsAtAll(x.DB, addr)
	if err != nil {
		l.Error("failed to check email existence", "err", err)
		writeError(w, errInternal, http.StatusInternalServerError)
		return
	}
	insert := !existsAtAll
	if existsAtAll {
		existsForDid, err := db.CheckEmailExists(x.DB, did, addr)
		if err != nil {
			l.Error("failed to check email for did", "err", err)
			writeError(w, errInternal, http.StatusInternalServerError)
			return
		}
		if existsForDid {
			existing, err := db.GetEmail(x.DB, did, addr)
			if err != nil {
				l.Error("failed to get email", "err", err)
				writeError(w, errInternal, http.StatusInternalServerError)
				return
			}
			if existing.Verified {
				writeError(w, xrpcErrorTag("EmailAlreadyRegistered", "this email address is already on your account"), http.StatusConflict)
				return
			}
		} else {
			reclaimed, err := x.reclaimDeletedOwner(r.Context(), l, addr)
			if err != nil {
				l.Error("failed to reclaim email", "err", err)
				writeError(w, errInternal, http.StatusInternalServerError)
				return
			}
			if !reclaimed {
				writeError(w, xrpcErrorTag("EmailAlreadyRegistered", "an account already exists for this email"), http.StatusConflict)
				return
			}
			insert = true
		}
	}
	claimed, err := db.ClaimEmailVerification(x.DB, addr, signupEmailCooldown)
	if err != nil {
		l.Error("failed to reserve verification email", "err", err)
		writeError(w, errInternal, http.StatusInternalServerError)
		return
	}
	if !claimed {
		w.WriteHeader(http.StatusOK)
		return
	}
	releaseClaim := true
	defer func() {
		if releaseClaim {
			_ = db.ReleaseEmailVerification(x.DB, addr)
		}
	}()

	if insert {
		// two requests racing for a reclaimed address: the unique index picks the winner
		if err := db.InsertUnverifiedEmail(x.DB, did, addr, token); err != nil {
			if db.IsUniqueConstraintErr(err) {
				writeError(w, xrpcErrorTag("EmailAlreadyRegistered", "an account already exists for this email"), http.StatusConflict)
				return
			}
			l.Error("failed to insert email", "err", err)
			writeError(w, errInternal, http.StatusInternalServerError)
			return
		}
	} else {
		refreshed, err := db.RefreshVerificationCode(x.DB, did, addr, token, signupEmailCooldown)
		if err != nil {
			l.Error("failed to update verification token", "err", err)
			writeError(w, errInternal, http.StatusInternalServerError)
			return
		}
		if !refreshed {
			releaseClaim = false
			w.WriteHeader(http.StatusOK)
			return
		}
	}
	releaseClaim = false

	link := x.verifyLink(token)
	text := "Verify your email address on Tangled: " + link
	body := `<p style="font-size:15px;line-height:24px;margin:0 0 16px 0;">Verify your email address on Tangled with the link below.</p>
<p style="font-size:15px;line-height:24px;margin:0 0 16px 0;">
  <a href="` + link + `" style="color:#0a0a0a;text-decoration:underline;">Verify email address</a>
</p>
<p style="font-size:13px;line-height:20px;margin:0;color:#737373;word-break:break-all;">Or open ` + link + `</p>`
	html := emailtemplate.Shell("Verify your email on Tangled", body, x.Config.Resend.AssetsURL)
	if err := x.Sender.Send(mailer.Message{To: addr, Subject: "Verify your email on Tangled", Text: text, Html: html}); err != nil {
		l.Error("failed to send verification email", "err", err)
		writeError(w, errInternal, http.StatusInternalServerError)
		return
	}

	w.WriteHeader(http.StatusOK)
}

func (x *Xrpc) AccountVerifyEmail(w http.ResponseWriter, r *http.Request) {
	l := x.Logger.With("handler", "AccountVerifyEmail")

	var input tangled.TempAccountVerifyEmail_Input
	if err := json.NewDecoder(r.Body).Decode(&input); err != nil {
		writeError(w, errBadRequestBody, http.StatusBadRequest)
		return
	}
	token := strings.TrimSpace(input.Token)
	if token == "" {
		writeError(w, xrpcErrorTag("InvalidCode", "invalid or expired verification link"), http.StatusBadRequest)
		return
	}

	// count + promote plus the token burn, in one transaction; the conditional
	// burn is the single-use gate, so exactly one concurrent click wins
	tx, err := x.DB.BeginTx(r.Context(), nil)
	if err != nil {
		l.Error("failed to begin verification transaction", "err", err)
		writeError(w, errInternal, http.StatusInternalServerError)
		return
	}
	defer tx.Rollback()

	row, err := db.GetEmailByToken(tx, token)
	if err != nil {
		if errors.Is(err, sql.ErrNoRows) {
			writeError(w, xrpcErrorTag("InvalidCode", "invalid or expired verification link"), http.StatusBadRequest)
			return
		}
		l.Error("failed to look up verification token", "err", err)
		writeError(w, errInternal, http.StatusInternalServerError)
		return
	}

	result, err := tx.Exec(`update emails set verified = true, verification_code = ''
		where verification_code = ? and verified = false`, token)
	if err != nil {
		l.Error("failed to mark email verified", "err", err)
		writeError(w, errInternal, http.StatusInternalServerError)
		return
	}
	redeemed, err := result.RowsAffected()
	if err != nil {
		l.Error("failed to read redeemed rows", "err", err)
		writeError(w, errInternal, http.StatusInternalServerError)
		return
	}
	if redeemed == 0 {
		writeError(w, xrpcErrorTag("InvalidCode", "invalid or expired verification link"), http.StatusBadRequest)
		return
	}

	verifiedCount, err := db.CountVerifiedEmails(tx, row.Did)
	if err != nil {
		l.Error("failed to count verified emails", "err", err)
		writeError(w, errInternal, http.StatusInternalServerError)
		return
	}
	becamePrimary := verifiedCount == 1
	revertPds := func() {}
	if becamePrimary {
		if err := db.MakeEmailPrimary(tx, row.Did, row.Address); err != nil {
			l.Error("failed to make email primary", "err", err)
			writeError(w, errInternal, http.StatusInternalServerError)
			return
		}
		revertPds, err = x.syncPdsEmail(row.Did, row.Address)
		if err != nil {
			l.Error("failed to update PDS email", "err", err, "did", row.Did)
			writeError(w, errUpstream, http.StatusBadGateway)
			return
		}
	}
	if err := tx.Commit(); err != nil {
		revertPds()
		l.Error("failed to commit verification", "err", err)
		writeError(w, errInternal, http.StatusInternalServerError)
		return
	}

	l.Info("email verified", "email", row.Address, "primary", becamePrimary)

	if x.KV != nil {
		x.KV.PutEmailDid(row.Address, row.Did)
		if becamePrimary {
			x.KV.SetPrimaryEmail(row.Did, row.Address)
		}
	}

	x.writeJSON(w, &tangled.TempAccountVerifyEmail_Output{Email: row.Address})
}
