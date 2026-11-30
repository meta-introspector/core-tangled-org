package xrpc

import (
	"context"
	"encoding/json"
	"log/slog"
	"net/http"
	"runtime/debug"

	"github.com/bluesky-social/indigo/atproto/syntax"
	"github.com/go-chi/chi/v5"
	tangled "tangled.org/core/api/org_tangled"
	shTangled "tangled.org/core/api/tangled"
	"tangled.org/core/deliberi/analytics"
	config "tangled.org/core/deliberi/config"
	db "tangled.org/core/deliberi/db"
	"tangled.org/core/deliberi/kv"
	"tangled.org/core/deliberi/mailer"
	"tangled.org/core/idresolver"
	xrpcerr "tangled.org/core/xrpc/errors"
	"tangled.org/core/xrpc/serviceauth"
)

const ActorDid = serviceauth.ActorDid

type Xrpc struct {
	DB           *db.DB
	Config       *config.Config
	Logger       *slog.Logger
	ServiceAuth  *serviceauth.ServiceAuth
	IdResolver   *idresolver.Resolver
	Sender       *mailer.Sender
	KV           kv.EmailKV
	Invites      InviteReconciler
	SpaceNotices chan<- SpaceNotice
	NotifyToken  string
	noticeReplay serviceauth.ReplayGuard
	// nil when analytics is off
	Analytics *analytics.Client
	// asks an email owner's pds whether it is deleted, nil keeps those emails held
	PdsProbe *http.Client
}

type InviteReconciler interface {
	Reconcile(ctx context.Context, recipientDid string)
}

func (x *Xrpc) Router() http.Handler {
	r := chi.NewRouter()
	r.Use(x.cors)

	r.Get("/_health", x.health)
	if x.Config.Dev && x.Config.IngestedToken != "" {
		r.Get("/_ingested", x.ingested)
	}
	r.Post("/"+tangled.TempAccountBeginSignupNSID, x.AccountBeginSignup)
	r.Post("/"+tangled.TempAccountResendSignupNSID, x.AccountResendSignup)
	r.Get("/"+tangled.TempAccountGetSignupNSID, x.AccountGetSignup)
	r.Post("/"+tangled.TempAccountCompleteSignupNSID, x.AccountCompleteSignup)
	r.Post("/"+tangled.TempAccountVerifyEmailNSID, x.AccountVerifyEmail)
	r.Post("/"+tangled.TempNewsletterSignupNSID, x.NewsletterSignup)
	r.Group(func(r chi.Router) {
		r.Use(x.ServiceAuth.VerifyServiceAuth)

		r.Post("/"+shTangled.IdentityResolveCommittersNSID, x.ResolveCommitters)

		r.Post("/"+tangled.SpaceConfirmNotifyNSID, x.confirmNotify)
		r.Post("/"+tangled.SpaceNotifyWriteNSID, x.spaceNotice(SpaceChanged))
		r.Post("/"+tangled.KnotNotifyLeaseGrantedNSID, x.spaceNotice(SpaceChanged))
		r.Post("/"+tangled.KnotNotifyLeaseLapsedNSID, x.spaceNotice(SpaceLapsed))
		r.Post("/"+tangled.SpaceNotifySpaceDeletedNSID, x.spaceNotice(SpaceDeleted))

		r.Get("/"+tangled.TempNotificationListNotificationsNSID, x.NotificationList)
		r.Get("/"+tangled.TempNotificationGetUnreadCountNSID, x.NotificationGetUnreadCount)
		r.Post("/"+tangled.TempNotificationUpdateSeenNSID, x.NotificationUpdateSeen)
		r.Post("/"+tangled.TempNotificationMarkAllReadNSID, x.NotificationMarkAllRead)
		r.Post("/"+tangled.TempNotificationMarkEntityReadNSID, x.NotificationMarkEntityRead)
		r.Get("/"+tangled.TempNotificationGetPreferencesNSID, x.NotificationGetPreferences)
		r.Post("/"+tangled.TempNotificationUpdatePreferencesNSID, x.NotificationUpdatePreferences)

		r.Get("/"+tangled.TempAccountListEmailsNSID, x.AccountListEmails)
		r.Post("/"+tangled.TempAccountDeleteEmailNSID, x.AccountDeleteEmail)
		r.Post("/"+tangled.TempAccountSetPrimaryEmailNSID, x.AccountSetPrimaryEmail)
		r.Post("/"+tangled.TempAccountAddEmailNSID, x.AccountAddEmail)
		r.Post("/"+tangled.TempAccountSubscribeNewsletterNSID, x.AccountSubscribeNewsletter)
		r.Post("/"+tangled.TempAccountDismissNewsletterNSID, x.AccountDismissNewsletter)
		r.Get("/"+tangled.TempAccountGetNewsletterPreferenceNSID, x.AccountGetNewsletterPreference)
	})

	return r
}

const timeFormat = "2006-01-02T15:04:05.000Z"

func (x *Xrpc) health(w http.ResponseWriter, r *http.Request) {
	x.writeJSON(w, map[string]string{"version": serviceVersion()})
}

func serviceVersion() string {
	info, ok := debug.ReadBuildInfo()
	if !ok {
		return "dev"
	}
	for _, s := range info.Settings {
		if s.Key == "vcs.revision" && s.Value != "" {
			return s.Value
		}
	}
	return "dev"
}

// cors opens the xrpc endpoints to browser origins; bearer auth, not cookies,
// makes a wildcard origin safe
func (x *Xrpc) cors(next http.Handler) http.Handler {
	return http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		w.Header().Set("Access-Control-Allow-Origin", "*")
		w.Header().Set("Access-Control-Allow-Methods", "GET, POST, OPTIONS")
		w.Header().Set("Access-Control-Allow-Headers", "Content-Type, Authorization")
		w.Header().Set("Access-Control-Max-Age", "86400")
		if r.Method == http.MethodOptions {
			w.WriteHeader(http.StatusNoContent)
			return
		}
		next.ServeHTTP(w, r)
	})
}

func writeError(w http.ResponseWriter, e xrpcerr.XrpcError, status int) {
	w.Header().Set("Content-Type", "application/json")
	w.WriteHeader(status)
	json.NewEncoder(w).Encode(e)
}

func (x *Xrpc) writeJSON(w http.ResponseWriter, v any) {
	w.Header().Set("Content-Type", "application/json")
	json.NewEncoder(w).Encode(v)
}

func actorDid(r *http.Request) (string, bool) {
	did, ok := r.Context().Value(ActorDid).(syntax.DID)
	if !ok {
		return "", false
	}
	return did.String(), true
}

var (
	errInternal       = xrpcErrorTag("InternalError", "internal server error")
	errBadRequestBody = xrpcErrorTag("InvalidRequest", "invalid request body")
	errUpstream       = xrpcErrorTag("UpstreamError", "an upstream service failed")
)

func xrpcErrorTag(tag, message string) xrpcerr.XrpcError {
	return xrpcerr.NewXrpcError(xrpcerr.WithTag(tag), xrpcerr.WithMessage(message))
}

func badRequestError(message string) xrpcerr.XrpcError {
	return xrpcErrorTag("InvalidRequest", message)
}
