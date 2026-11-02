package main

import (
	"bytes"
	"context"
	"crypto"
	"crypto/sha256"
	"encoding/base64"
	"encoding/hex"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"maps"
	"net/http"
	"net/url"
	"os"
	"slices"
	"time"

	"github.com/bluesky-social/indigo/atproto/atcrypto"
	"github.com/bluesky-social/indigo/atproto/auth"
	"github.com/bluesky-social/indigo/atproto/syntax"
	"github.com/did-method-plc/go-didplc/didplc"
	"gitlab.com/yawning/secp256k1-voi/secec"
)

const usage = `usage:
  seed account <user> <expected-did>
  seed repo-genesis <tag> <expected-did>
  seed repo-handover <did> <knot-key>
  seed repo-lend <did> <knot-key>
  seed repo-return <did>
  seed labeler <did> <labeler-url>`

type env struct {
	pdsURL        string
	pdsHostname   string
	adminPassword string
	password      string
	knotURL       string
	plc           *didplc.Client
	signer        *secec.PrivateKey
	atKey         atcrypto.PrivateKey
	didKey        string
}

func main() {
	if len(os.Args) != 3 && len(os.Args) != 4 {
		fmt.Fprintln(os.Stderr, usage)
		os.Exit(2)
	}
	e, err := loadEnv()
	if err == nil {
		ctx := context.Background()
		a, b := os.Args[2], ""
		if len(os.Args) == 4 {
			b = os.Args[3]
		}
		switch os.Args[1] {
		case "account":
			err = e.account(ctx, a, b)
		case "repo-genesis":
			err = e.repoGenesis(ctx, a, b)
		case "repo-handover":
			err = e.repoHandover(ctx, a, b, true)
		case "repo-lend":
			err = e.repoHandover(ctx, a, b, false)
		case "repo-return":
			err = e.repoReturn(ctx, a)
		case "labeler":
			err = e.labeler(ctx, a, b)
		default:
			fmt.Fprintln(os.Stderr, usage)
			os.Exit(2)
		}
	}
	if err != nil {
		fmt.Fprintln(os.Stderr, "seed:", err)
		os.Exit(1)
	}
}

func loadEnv() (*env, error) {
	vars := map[string]string{}
	for _, name := range []string{"PDS_URL", "PDS_HOSTNAME", "PDS_ADMIN_PASSWORD", "PDS_PLC_ROTATION_KEY_K256_PRIVATE_KEY_HEX", "PLC_URL", "KNOT_HOSTNAME"} {
		vars[name] = os.Getenv(name)
		if vars[name] == "" {
			return nil, fmt.Errorf("%s must be set", name)
		}
	}
	raw, err := hex.DecodeString(vars["PDS_PLC_ROTATION_KEY_K256_PRIVATE_KEY_HEX"])
	if err != nil {
		return nil, fmt.Errorf("rotation key: %w", err)
	}
	signer, err := secec.NewPrivateKey(raw)
	if err != nil {
		return nil, fmt.Errorf("rotation key: %w", err)
	}
	atKey, err := atcrypto.ParsePrivateBytesK256(raw)
	if err != nil {
		return nil, fmt.Errorf("rotation key: %w", err)
	}
	pub, err := atKey.PublicKey()
	if err != nil {
		return nil, err
	}
	password := os.Getenv("PASSWORD")
	if password == "" {
		password = "password"
	}
	return &env{
		pdsURL:        vars["PDS_URL"],
		pdsHostname:   vars["PDS_HOSTNAME"],
		adminPassword: vars["PDS_ADMIN_PASSWORD"],
		password:      password,
		knotURL:       "https://" + vars["KNOT_HOSTNAME"],
		plc:           &didplc.Client{DirectoryURL: vars["PLC_URL"]},
		signer:        signer,
		atKey:         atKey,
		didKey:        pub.DIDKey(),
	}, nil
}

func (e *env) account(ctx context.Context, user, expected string) error {
	handle := user + "." + e.pdsHostname
	genesis := didplc.RegularOp{
		Type:                "plc_operation",
		RotationKeys:        []string{e.didKey},
		VerificationMethods: map[string]string{"atproto": e.didKey},
		AlsoKnownAs:         []string{"at://" + handle},
		Services: map[string]didplc.OpService{
			"atproto_pds": {Type: "AtprotoPersonalDataServer", Endpoint: "https://" + e.pdsHostname},
		},
	}
	did, err := e.signGenesis(&genesis, expected)
	if err != nil {
		return err
	}

	var resolved struct {
		DID string `json:"did"`
	}
	err = e.xrpc(ctx, http.MethodGet, "com.atproto.identity.resolveHandle?handle="+url.QueryEscape(handle), "", nil, &resolved)
	var status *statusError
	switch {
	case err == nil && resolved.DID != did:
		return fmt.Errorf("%s already resolves to %s, expected %s", handle, resolved.DID, did)
	case err == nil:
		fmt.Fprintf(os.Stderr, "[skip] %s = %s\n", handle, did)
		fmt.Printf("%s\t%s\n", user, did)
		return nil
	case !errors.As(err, &status) || status.code != http.StatusBadRequest:
		return err
	}

	if err := e.submitGenesis(ctx, did, &genesis); err != nil {
		return err
	}

	var invite struct {
		Code string `json:"code"`
	}
	admin := "Basic " + base64.StdEncoding.EncodeToString([]byte("admin:"+e.adminPassword))
	if err := e.xrpc(ctx, http.MethodPost, "com.atproto.server.createInviteCode", admin, map[string]any{"useCount": 1}, &invite); err != nil {
		return err
	}

	lxm := syntax.NSID("com.atproto.server.createAccount")
	token, err := auth.SignServiceAuth(syntax.DID(did), "did:web:"+e.pdsHostname, time.Minute, &lxm, e.atKey)
	if err != nil {
		return err
	}
	var session struct {
		AccessJwt string `json:"accessJwt"`
	}
	if err := e.xrpc(ctx, http.MethodPost, "com.atproto.server.createAccount", "Bearer "+token, map[string]string{
		"did":        did,
		"handle":     handle,
		"email":      user + "@" + e.pdsHostname,
		"password":   e.password,
		"inviteCode": invite.Code,
	}, &session); err != nil {
		return err
	}
	bearer := "Bearer " + session.AccessJwt

	var creds struct {
		RotationKeys        []string                    `json:"rotationKeys"`
		AlsoKnownAs         []string                    `json:"alsoKnownAs"`
		VerificationMethods map[string]string           `json:"verificationMethods"`
		Services            map[string]didplc.OpService `json:"services"`
	}
	if err := e.xrpc(ctx, http.MethodGet, "com.atproto.identity.getRecommendedDidCredentials", bearer, nil, &creds); err != nil {
		return err
	}
	if err := e.submitUpdate(ctx, did, func(last *didplc.RegularOp) didplc.RegularOp {
		return didplc.RegularOp{
			Type:                "plc_operation",
			RotationKeys:        creds.RotationKeys,
			VerificationMethods: creds.VerificationMethods,
			AlsoKnownAs:         creds.AlsoKnownAs,
			Services:            creds.Services,
		}
	}); err != nil {
		return err
	}

	if err := e.xrpc(ctx, http.MethodPost, "com.atproto.server.activateAccount", bearer, nil, nil); err != nil {
		return err
	}
	fmt.Fprintf(os.Stderr, "[create] %s = %s (password: %s)\n", handle, did, e.password)
	fmt.Printf("%s\t%s\n", user, did)
	return nil
}

func (e *env) repoGenesis(ctx context.Context, tag, expected string) error {
	genesis := didplc.RegularOp{
		Type:                "plc_operation",
		RotationKeys:        []string{e.didKey},
		VerificationMethods: map[string]string{},
		AlsoKnownAs:         []string{},
		Services: map[string]didplc.OpService{
			"tangled_knot": {Type: "TangledKnot", Endpoint: e.knotURL + "/repo/" + tag},
		},
	}
	did, err := e.signGenesis(&genesis, expected)
	if err != nil {
		return err
	}
	if err := e.submitGenesis(ctx, did, &genesis); err != nil {
		return err
	}
	fmt.Println(did)
	return nil
}

// repoHandover points #atproto and #atproto_pds at the knot, which is what org.tangled.repo.createRepo
// checks. With rotate it also hands the knot the rotation key for good; without (repo-lend) the
// seed keeps it, so repo-return can take the account back once the knot has created the repo.
func (e *env) repoHandover(ctx context.Context, did, knotKey string, rotate bool) error {
	knotDIDKey := "did:key:" + knotKey
	return e.submitUpdate(ctx, did, func(last *didplc.RegularOp) didplc.RegularOp {
		rotation := last.RotationKeys
		if rotate {
			rotation = []string{knotDIDKey}
		}
		if slices.Equal(last.RotationKeys, rotation) && last.VerificationMethods["atproto"] == knotDIDKey &&
			last.Services["atproto_pds"].Endpoint == e.knotURL {
			return didplc.RegularOp{}
		}
		methods := maps.Clone(last.VerificationMethods)
		methods["atproto"] = knotDIDKey
		services := maps.Clone(last.Services)
		services["atproto_pds"] = didplc.OpService{Type: "AtprotoPersonalDataServer", Endpoint: e.knotURL}
		return didplc.RegularOp{
			Type:                "plc_operation",
			RotationKeys:        rotation,
			VerificationMethods: methods,
			AlsoKnownAs:         last.AlsoKnownAs,
			Services:            services,
		}
	})
}

// repoReturn hands a lent repo DID back to its pds account: records stay on the pds, and
// #tangled_knot tells git clients where the repository lives. The knot keeps no rotation key,
// so its PLC sweeper gives up on the DID instead of pulling #atproto_pds back.
func (e *env) repoReturn(ctx context.Context, did string) error {
	var session struct {
		AccessJwt string `json:"accessJwt"`
	}
	if err := e.xrpc(ctx, http.MethodPost, "com.atproto.server.createSession", "", map[string]string{
		"identifier": did,
		"password":   e.password,
	}, &session); err != nil {
		return err
	}
	var creds struct {
		RotationKeys        []string                    `json:"rotationKeys"`
		AlsoKnownAs         []string                    `json:"alsoKnownAs"`
		VerificationMethods map[string]string           `json:"verificationMethods"`
		Services            map[string]didplc.OpService `json:"services"`
	}
	if err := e.xrpc(ctx, http.MethodGet, "com.atproto.identity.getRecommendedDidCredentials", "Bearer "+session.AccessJwt, nil, &creds); err != nil {
		return err
	}
	creds.Services["tangled_knot"] = didplc.OpService{Type: "TangledKnot", Endpoint: e.knotURL}
	return e.submitUpdate(ctx, did, func(last *didplc.RegularOp) didplc.RegularOp {
		if slices.Equal(last.RotationKeys, creds.RotationKeys) &&
			maps.Equal(last.VerificationMethods, creds.VerificationMethods) &&
			maps.Equal(last.Services, creds.Services) {
			return didplc.RegularOp{}
		}
		return didplc.RegularOp{
			Type:                "plc_operation",
			RotationKeys:        creds.RotationKeys,
			VerificationMethods: creds.VerificationMethods,
			AlsoKnownAs:         last.AlsoKnownAs,
			Services:            creds.Services,
		}
	})
}

// labeler makes did an ozone labeler: #atproto_label is the key ozone signs labels with
// (OZONE_SIGNING_KEY_HEX), #atproto_labeler is where its subscribeLabels stream lives.
// The account's rotation key is the pds one the seed signs with, so no email token is needed.
func (e *env) labeler(ctx context.Context, did, endpoint string) error {
	raw, err := hex.DecodeString(os.Getenv("OZONE_SIGNING_KEY_HEX"))
	if err != nil || len(raw) == 0 {
		return fmt.Errorf("OZONE_SIGNING_KEY_HEX must be a hex k256 private key")
	}
	key, err := atcrypto.ParsePrivateBytesK256(raw)
	if err != nil {
		return fmt.Errorf("OZONE_SIGNING_KEY_HEX: %w", err)
	}
	pub, err := key.PublicKey()
	if err != nil {
		return err
	}
	labelKey := pub.DIDKey()
	if err := e.submitUpdate(ctx, did, func(last *didplc.RegularOp) didplc.RegularOp {
		if last.VerificationMethods["atproto_label"] == labelKey &&
			last.Services["atproto_labeler"].Endpoint == endpoint {
			return didplc.RegularOp{}
		}
		methods := maps.Clone(last.VerificationMethods)
		methods["atproto_label"] = labelKey
		services := maps.Clone(last.Services)
		services["atproto_labeler"] = didplc.OpService{Type: "AtprotoLabeler", Endpoint: endpoint}
		return didplc.RegularOp{
			Type:                "plc_operation",
			RotationKeys:        last.RotationKeys,
			VerificationMethods: methods,
			AlsoKnownAs:         last.AlsoKnownAs,
			Services:            services,
		}
	}); err != nil {
		return err
	}
	fmt.Fprintf(os.Stderr, "[labeler] %s → %s (label key %s)\n", did, endpoint, labelKey)
	return nil
}

func (e *env) sign(op *didplc.RegularOp) error {
	hash := sha256.Sum256(op.UnsignedCBORBytes())
	sig, err := e.signer.Sign(secec.RFC6979SHA256(), hash[:], &secec.ECDSAOptions{Hash: crypto.SHA256, Encoding: secec.EncodingCompact})
	if err != nil {
		return err
	}
	encoded := base64.RawURLEncoding.EncodeToString(sig)
	op.Sig = &encoded
	return nil
}

func (e *env) signGenesis(op *didplc.RegularOp, expected string) (string, error) {
	if err := e.sign(op); err != nil {
		return "", err
	}
	did, err := op.DID()
	if err != nil {
		return "", err
	}
	if did != expected {
		return "", fmt.Errorf("genesis DID is %s, expected %s", did, expected)
	}
	return did, nil
}

func (e *env) submitGenesis(ctx context.Context, did string, op *didplc.RegularOp) error {
	_, err := e.plc.Resolve(ctx, did)
	if errors.Is(err, didplc.ErrDIDNotFound) {
		return e.plc.Submit(ctx, did, op)
	}
	return err
}

func (e *env) submitUpdate(ctx context.Context, did string, next func(last *didplc.RegularOp) didplc.RegularOp) error {
	log, err := e.plc.OpLog(ctx, did)
	if err != nil {
		return err
	}
	last := log[len(log)-1].Regular
	if last == nil {
		return fmt.Errorf("%s: last PLC operation isn't a plc_operation", did)
	}
	op := next(last)
	if op.Type == "" {
		return nil
	}
	prev := last.CID().String()
	op.Prev = &prev
	if err := e.sign(&op); err != nil {
		return err
	}
	return e.plc.Submit(ctx, did, &op)
}

type statusError struct {
	code int
	body string
}

func (s *statusError) Error() string {
	return fmt.Sprintf("HTTP %d: %s", s.code, s.body)
}

func (e *env) xrpc(ctx context.Context, method, path, authorization string, in, out any) error {
	var body io.Reader
	if in != nil {
		encoded, err := json.Marshal(in)
		if err != nil {
			return err
		}
		body = bytes.NewReader(encoded)
	}
	req, err := http.NewRequestWithContext(ctx, method, e.pdsURL+"/xrpc/"+path, body)
	if err != nil {
		return err
	}
	if in != nil {
		req.Header.Set("Content-Type", "application/json")
	}
	if authorization != "" {
		req.Header.Set("Authorization", authorization)
	}
	resp, err := http.DefaultClient.Do(req)
	if err != nil {
		return err
	}
	defer resp.Body.Close()
	respBody, err := io.ReadAll(resp.Body)
	if err != nil {
		return err
	}
	if resp.StatusCode != http.StatusOK {
		return fmt.Errorf("%s: %w", path, &statusError{code: resp.StatusCode, body: string(respBody)})
	}
	if out == nil {
		return nil
	}
	return json.Unmarshal(respBody, out)
}
