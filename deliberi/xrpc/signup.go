package xrpc

import (
	"bytes"
	"database/sql"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"net/http"
	"net/url"
	"regexp"
	"strings"
	"time"

	tangled "tangled.org/core/api/org_tangled"
	db "tangled.org/core/deliberi/db"
	appviewemail "tangled.org/core/deliberi/email"
	"tangled.org/core/deliberi/emailtemplate"
	"tangled.org/core/deliberi/mailer"
	"tangled.org/core/deliberi/models"
)

var subdomainRegex = regexp.MustCompile(`^[a-z0-9]([a-z0-9-]{2,61}[a-z0-9])?$`)

var errEmailAlreadyRegistered = errors.New("email already registered")

type pdsRejection struct {
	tag     string
	message string
}

func (e *pdsRejection) Error() string { return e.tag + ": " + e.message }

var pdsRejections = map[string]pdsRejection{
	"HandleNotAvailable": {"UsernameNotAvailable", "this username is already taken"},
	"InvalidHandle":      {"InvalidUsername", "this username is not allowed"},
	"InvalidPassword":    {"InvalidPassword", "this password is not allowed"},
}

const signupEmailCooldown = time.Minute

func withinSignupCooldown(lastSent string) bool {
	t, err := time.Parse(time.RFC3339, lastSent)
	if err != nil {
		return false
	}
	return time.Since(t) < signupEmailCooldown
}

var (
	errCaptchaRejected      = errors.New("captcha verification failed")
	errCaptchaNotConfigured = errors.New("turnstile secret key not configured")
)

var turnstileClient = &http.Client{Timeout: 10 * time.Second}

var pdsClient = &http.Client{Timeout: 10 * time.Second}

type turnstileResponse struct {
	Success     bool     `json:"success"`
	ErrorCodes  []string `json:"error-codes,omitempty"`
	ChallengeTs string   `json:"challenge_ts,omitempty"`
	Hostname    string   `json:"hostname,omitempty"`
}

func (x *Xrpc) verifyTurnstile(token string, r *http.Request) error {
	if token == "" {
		return errCaptchaRejected
	}
	if x.Config.TurnstileSecretKey == "" {
		return errCaptchaNotConfigured
	}

	data := url.Values{}
	data.Set("secret", x.Config.TurnstileSecretKey)
	data.Set("response", token)

	if remoteIP := r.Header.Get("CF-Connecting-IP"); remoteIP != "" {
		data.Set("remoteip", remoteIP)
	} else if remoteIP := r.Header.Get("X-Forwarded-For"); remoteIP != "" {
		if ips := strings.Split(remoteIP, ","); len(ips) > 0 {
			data.Set("remoteip", strings.TrimSpace(ips[0]))
		}
	} else {
		data.Set("remoteip", r.RemoteAddr)
	}

	req, err := http.NewRequestWithContext(r.Context(), http.MethodPost, x.Config.TurnstileVerifyURL, strings.NewReader(data.Encode()))
	if err != nil {
		return fmt.Errorf("failed to build turnstile request: %w", err)
	}
	req.Header.Set("Content-Type", "application/x-www-form-urlencoded")

	resp, err := turnstileClient.Do(req)
	if err != nil {
		return fmt.Errorf("failed to verify turnstile token: %w", err)
	}
	defer resp.Body.Close()

	if resp.StatusCode != http.StatusOK {
		body, _ := io.ReadAll(io.LimitReader(resp.Body, 1024))
		return fmt.Errorf("turnstile siteverify status %d: %s", resp.StatusCode, strings.TrimSpace(string(body)))
	}

	var ts turnstileResponse
	if err := json.NewDecoder(resp.Body).Decode(&ts); err != nil {
		return fmt.Errorf("failed to decode turnstile response: %w", err)
	}
	if !ts.Success {
		x.Logger.Warn("turnstile rejected token", "error_codes", ts.ErrorCodes)
		return errCaptchaRejected
	}
	return nil
}

func isValidSubdomain(name string) bool {
	return len(name) >= 4 && len(name) <= 63 && subdomainRegex.MatchString(name)
}

func (x *Xrpc) AccountBeginSignup(w http.ResponseWriter, r *http.Request) {
	l := x.Logger.With("handler", "AccountBeginSignup")

	if !x.Config.SignupEnabled() {
		writeError(w, xrpcErrorTag("SignupDisabled", "signing up is not currently enabled"), http.StatusFailedDependency)
		return
	}

	var input tangled.TempAccountBeginSignup_Input
	if err := json.NewDecoder(r.Body).Decode(&input); err != nil {
		writeError(w, errBadRequestBody, http.StatusBadRequest)
		return
	}

	if err := x.verifyTurnstile(input.TurnstileToken, r); err != nil {
		switch {
		case errors.Is(err, errCaptchaRejected):
			l.Warn("captcha verification failed", "err", err)
			writeError(w, xrpcErrorTag("CaptchaFailed", "captcha verification failed, please try again"), http.StatusBadRequest)
		case errors.Is(err, errCaptchaNotConfigured):
			l.Error("turnstile secret key not configured; refusing signups")
			writeError(w, errInternal, http.StatusInternalServerError)
		default:
			l.Error("turnstile verification upstream failed", "err", err)
			writeError(w, errInternal, http.StatusInternalServerError)
		}
		return
	}

	email := canonicalEmail(input.Email)

	if !appviewemail.IsValidEmail(email) {
		writeError(w, xrpcErrorTag("InvalidEmail", "invalid email address"), http.StatusBadRequest)
		return
	}

	exists, err := db.CheckEmailExistsAtAll(x.DB, email)
	if err != nil {
		l.Error("failed to check email existence", "err", err)
		writeError(w, errInternal, http.StatusInternalServerError)
		return
	}
	if exists {
		writeError(w, xrpcErrorTag("EmailAlreadyRegistered", "an account already exists for this email"), http.StatusConflict)
		return
	}

	if pending, err := db.GetInflightByEmail(x.DB, email); err == nil && withinSignupCooldown(pending.LastSent) {
		writeError(w, xrpcErrorTag("TooManyRequests", "please wait a moment before requesting another email"), http.StatusTooManyRequests)
		return
	} else if err != nil && !errors.Is(err, sql.ErrNoRows) {
		l.Error("failed to check pending signup", "err", err)
		writeError(w, errInternal, http.StatusInternalServerError)
		return
	}

	token, err := generateVerificationToken()
	if err != nil {
		l.Error("failed to generate verification token", "err", err)
		writeError(w, errInternal, http.StatusInternalServerError)
		return
	}

	// the invite code never leaves deliberi: the emailed link only carries the
	// verification token, and completeSignup redeems the stored code internally
	code, err := x.pdsCreateInviteCode()
	if err != nil {
		l.Error("failed to create invite code", "err", err)
		writeError(w, errUpstream, http.StatusBadGateway)
		return
	}

	if err := db.AddInflightSignup(x.DB, models.InflightSignup{Email: email, InviteCode: code, VerificationToken: token}); err != nil {
		l.Error("failed to add inflight signup", "err", err)
		writeError(w, errInternal, http.StatusInternalServerError)
		return
	}

	link := x.signupLink(token)
	text, html := signupLinkEmail(link, x.Config.Resend.AssetsURL)
	if err := x.Sender.Send(mailer.Message{To: email, Subject: "Finish signing up for Tangled", Text: text, Html: html}); err != nil {
		l.Error("failed to send signup email", "err", err)
		writeError(w, errInternal, http.StatusInternalServerError)
		return
	}

	w.WriteHeader(http.StatusOK)
}

// AccountResendSignup re-mails the same live link — same token, no new invite code.
func (x *Xrpc) AccountResendSignup(w http.ResponseWriter, r *http.Request) {
	l := x.Logger.With("handler", "AccountResendSignup")

	if !x.Config.SignupEnabled() {
		writeError(w, xrpcErrorTag("SignupDisabled", "signing up is not currently enabled"), http.StatusFailedDependency)
		return
	}

	var input tangled.TempAccountResendSignup_Input
	if err := json.NewDecoder(r.Body).Decode(&input); err != nil {
		writeError(w, errBadRequestBody, http.StatusBadRequest)
		return
	}
	email := canonicalEmail(input.Email)
	if !appviewemail.IsValidEmail(email) {
		writeError(w, xrpcErrorTag("InvalidEmail", "invalid email address"), http.StatusBadRequest)
		return
	}

	inflight, err := db.GetInflightByEmail(x.DB, email)
	if err != nil {
		if errors.Is(err, sql.ErrNoRows) {
			if serr := db.DeleteExpiredInflightSignups(x.DB); serr != nil {
				l.Error("failed to sweep expired signups", "err", serr)
			}
			writeError(w, xrpcErrorTag("NoPendingSignup", "no link is waiting for this email; sign up again"), http.StatusNotFound)
			return
		}
		l.Error("failed to get inflight signup", "err", err)
		writeError(w, errInternal, http.StatusInternalServerError)
		return
	}

	if withinSignupCooldown(inflight.LastSent) {
		writeError(w, xrpcErrorTag("TooManyRequests", "please wait a moment before requesting another email"), http.StatusTooManyRequests)
		return
	}

	link := x.signupLink(inflight.VerificationToken)
	text, html := signupLinkEmail(link, x.Config.Resend.AssetsURL)
	if err := x.Sender.Send(mailer.Message{To: email, Subject: "Finish signing up for Tangled", Text: text, Html: html}); err != nil {
		l.Error("failed to resend signup email", "err", err)
		writeError(w, errInternal, http.StatusInternalServerError)
		return
	}
	if err := db.UpdateInflightLastSent(x.DB, email); err != nil {
		l.Error("failed to record resend", "err", err)
	}

	w.WriteHeader(http.StatusOK)
}

func (x *Xrpc) AccountGetSignup(w http.ResponseWriter, r *http.Request) {
	l := x.Logger.With("handler", "AccountGetSignup")

	if !x.Config.SignupEnabled() {
		writeError(w, xrpcErrorTag("SignupDisabled", "signing up is not currently enabled"), http.StatusFailedDependency)
		return
	}

	token := strings.TrimSpace(r.URL.Query().Get("token"))
	if token == "" {
		writeError(w, xrpcErrorTag("InvalidCode", "invalid or expired verification link"), http.StatusBadRequest)
		return
	}

	inflight, err := db.GetInflightByToken(x.DB, token)
	if err != nil {
		if errors.Is(err, sql.ErrNoRows) {
			writeError(w, xrpcErrorTag("InvalidCode", "invalid or expired verification link"), http.StatusBadRequest)
			return
		}
		l.Error("failed to get inflight signup for token", "err", err)
		writeError(w, errInternal, http.StatusInternalServerError)
		return
	}

	x.writeJSON(w, &tangled.TempAccountGetSignup_Output{Email: inflight.Email, Pds: x.Config.Pds.Host})
}

func (x *Xrpc) signupLink(token string) string {
	return strings.TrimSuffix(x.Config.BaseURL, "/") + "/signup/verify?token=" + token
}

const signupLinkNotice = "This link expires in 24 hours. If you didn't request it, you can ignore this email."

func signupLinkEmail(link, assetsURL string) (text, html string) {
	text = "Finish signing up for Tangled: " + link + "\n\n" + signupLinkNotice
	body := `<p style="font-size:15px;line-height:24px;margin:0 0 16px 0;">Finish signing up for Tangled with the link below.</p>
<p style="font-size:15px;line-height:24px;margin:0 0 16px 0;">
  <a href="` + link + `" style="color:#0a0a0a;text-decoration:underline;">Finish signing up</a>
</p>
<p style="font-size:13px;line-height:20px;margin:0 0 8px 0;color:#737373;word-break:break-all;">Or open ` + link + `</p>
<p style="font-size:13px;line-height:20px;margin:0;color:#737373;">` + signupLinkNotice + `</p>`
	return text, emailtemplate.Shell("Finish signing up for Tangled", body, assetsURL)
}

func (x *Xrpc) AccountCompleteSignup(w http.ResponseWriter, r *http.Request) {
	l := x.Logger.With("handler", "AccountCompleteSignup")

	if !x.Config.SignupEnabled() {
		writeError(w, xrpcErrorTag("SignupDisabled", "signing up is not currently enabled"), http.StatusFailedDependency)
		return
	}

	var input tangled.TempAccountCompleteSignup_Input
	if err := json.NewDecoder(r.Body).Decode(&input); err != nil {
		writeError(w, errBadRequestBody, http.StatusBadRequest)
		return
	}

	token := strings.TrimSpace(input.Token)
	if token == "" {
		writeError(w, xrpcErrorTag("InvalidCode", "invalid or expired verification link"), http.StatusBadRequest)
		return
	}

	if !isValidSubdomain(input.Username) {
		writeError(w, xrpcErrorTag("InvalidUsername", "invalid username"), http.StatusBadRequest)
		return
	}

	inflight, err := db.GetInflightByToken(x.DB, token)
	if err != nil {
		if errors.Is(err, sql.ErrNoRows) {
			if serr := db.DeleteExpiredInflightSignups(x.DB); serr != nil {
				l.Error("failed to sweep expired signups", "err", serr)
			}
			writeError(w, xrpcErrorTag("InvalidCode", "invalid or expired verification link"), http.StatusBadRequest)
			return
		}
		l.Error("failed to get inflight signup for token", "err", err)
		writeError(w, errInternal, http.StatusInternalServerError)
		return
	}
	emailAddr := canonicalEmail(inflight.Email)

	did, handle, err := x.provisionAccount(input.Username, input.Password, emailAddr, inflight.InviteCode)
	if err != nil {
		if errors.Is(err, errEmailAlreadyRegistered) {
			writeError(w, xrpcErrorTag("EmailAlreadyRegistered", "an account already exists for this email"), http.StatusConflict)
			return
		}
		var rejected *pdsRejection
		if errors.As(err, &rejected) {
			writeError(w, xrpcErrorTag(rejected.tag, rejected.message), http.StatusBadRequest)
			return
		}
		l.Error("failed to provision account", "err", err)
		writeError(w, errUpstream, http.StatusBadGateway)
		return
	}

	// the account is the occurrence: one signup per did
	x.Analytics.Capture("signup", did, did, nil)

	go func() {
		if err := db.DeleteInflightSignup(x.DB, emailAddr); err != nil {
			l.Error("failed to delete inflight signup", "err", err)
		}
	}()

	out := &tangled.TempAccountCompleteSignup_Output{Did: did, Handle: handle}
	if input.RequestUri != nil && *input.RequestUri != "" {
		// a stock pds has no such route, and the signup still succeeds
		authorization, err := x.pdsPreauthorize(did, *input.RequestUri)
		if err != nil {
			l.Warn("pds did not authorize the new account", "err", err, "did", did)
		} else {
			out.Authorization = authorization
		}
	}
	x.writeJSON(w, out)
}

func (x *Xrpc) provisionAccount(username, password, emailAddr, code string) (did, handle string, err error) {
	success := false
	emailAdded := false
	defer func() {
		if success {
			return
		}
		x.Logger.Info("rolling back signup", "username", username, "did", did)
		if did != "" {
			if derr := x.pdsDeleteAccount(did); derr != nil {
				x.Logger.Error("failed to roll back PDS account", "err", derr, "did", did)
			}
		}
		if emailAdded {
			if derr := db.DeleteEmail(x.DB, did, emailAddr); derr != nil {
				x.Logger.Error("failed to roll back email row", "err", derr, "email", emailAddr)
			}
		}
	}()

	did, handle, err = x.pdsCreateAccount(username, password, emailAddr, code)
	if err != nil {
		return did, handle, err
	}

	if err = db.AddEmail(x.DB, models.Email{Did: did, Address: emailAddr, Verified: true, Primary: true}); err != nil {
		if db.IsUniqueConstraintErr(err) {
			// keep did/handle so the defer rolls the PDS account back
			return did, handle, errEmailAlreadyRegistered
		}
		return did, handle, err
	}
	emailAdded = true

	if x.KV != nil {
		x.KV.PutEmailDid(emailAddr, did)
		x.KV.SetPrimaryEmail(did, emailAddr)
	}

	success = true
	return did, handle, nil
}

func (x *Xrpc) pdsRequest(endpoint string, body any, useAuth bool) (*http.Response, error) {
	return x.pdsPost("/xrpc/"+endpoint, body, useAuth)
}

func (x *Xrpc) pdsPost(path string, body any, useAuth bool) (*http.Response, error) {
	jsonData, err := json.Marshal(body)
	if err != nil {
		return nil, err
	}
	req, err := http.NewRequest(http.MethodPost, x.Config.Pds.Host+path, bytes.NewBuffer(jsonData))
	if err != nil {
		return nil, err
	}
	req.Header.Set("Content-Type", "application/json")
	if useAuth {
		req.SetBasicAuth("admin", x.Config.Pds.AdminSecret)
	}
	return pdsClient.Do(req)
}

func pdsError(resp *http.Response, action string) error {
	var e struct {
		Error   string `json:"error"`
		Message string `json:"message"`
	}
	b, _ := io.ReadAll(resp.Body)
	if err := json.Unmarshal(b, &e); err == nil && e.Message != "" {
		return fmt.Errorf("failed to %s: %s - %s", action, e.Error, e.Message)
	}
	return fmt.Errorf("failed to %s, status %d", action, resp.StatusCode)
}

func createAccountError(resp *http.Response) error {
	var e struct {
		Error   string `json:"error"`
		Message string `json:"message"`
	}
	b, _ := io.ReadAll(resp.Body)
	if err := json.Unmarshal(b, &e); err != nil {
		return fmt.Errorf("failed to create account, status %d", resp.StatusCode)
	}
	if rejection, ok := pdsRejections[e.Error]; ok {
		return &rejection
	}
	return fmt.Errorf("failed to create account: %s - %s", e.Error, e.Message)
}

func (x *Xrpc) pdsCreateInviteCode() (string, error) {
	resp, err := x.pdsRequest("com.atproto.server.createInviteCode", map[string]any{"useCount": 1}, true)
	if err != nil {
		return "", err
	}
	defer resp.Body.Close()
	if resp.StatusCode != http.StatusOK {
		return "", pdsError(resp, "create invite code")
	}
	var result map[string]string
	if err := json.NewDecoder(resp.Body).Decode(&result); err != nil {
		return "", fmt.Errorf("failed to decode invite code response: %w", err)
	}
	return result["code"], nil
}

func (x *Xrpc) pdsCreateAccount(username, password, emailAddr, code string) (did, handle string, err error) {
	parsed, err := url.Parse(x.Config.Pds.Host)
	if err != nil {
		return "", "", fmt.Errorf("invalid PDS host URL: %w", err)
	}
	handle = fmt.Sprintf("%s.%s", username, parsed.Hostname())

	body := map[string]string{
		"email":      emailAddr,
		"handle":     handle,
		"password":   password,
		"inviteCode": code,
	}
	resp, err := x.pdsRequest("com.atproto.server.createAccount", body, false)
	if err != nil {
		return "", "", err
	}
	defer resp.Body.Close()
	if resp.StatusCode != http.StatusOK {
		return "", "", createAccountError(resp)
	}

	var result struct {
		DID string `json:"did"`
	}
	if err := json.NewDecoder(resp.Body).Decode(&result); err != nil {
		return "", "", fmt.Errorf("failed to decode create account response: %w", err)
	}
	return result.DID, handle, nil
}

// only tangled's pds build has this route (pds/preauthorize.mjs)
const pdsPreauthorizePath = "/_preauthorize"

func (x *Xrpc) pdsPreauthorize(did, requestUri string) (*tangled.TempAccountCompleteSignup_Authorization, error) {
	resp, err := x.pdsPost(pdsPreauthorizePath, map[string]string{"did": did, "requestUri": requestUri}, true)
	if err != nil {
		return nil, err
	}
	defer resp.Body.Close()
	if resp.StatusCode != http.StatusOK {
		return nil, pdsError(resp, "preauthorize")
	}
	var out tangled.TempAccountCompleteSignup_Authorization
	if err := json.NewDecoder(resp.Body).Decode(&out); err != nil {
		return nil, fmt.Errorf("failed to decode preauthorize response: %w", err)
	}
	if out.Code == "" || out.State == "" || out.Iss == "" {
		return nil, errors.New("preauthorize response is missing code, state or iss")
	}
	return &out, nil
}

func (x *Xrpc) pdsDeleteAccount(did string) error {
	resp, err := x.pdsRequest("com.atproto.admin.deleteAccount", map[string]string{"did": did}, true)
	if err != nil {
		return err
	}
	defer resp.Body.Close()
	if resp.StatusCode != http.StatusOK {
		return pdsError(resp, "delete account")
	}
	return nil
}
