package xrpc

import (
	"encoding/json"
	"fmt"
	"net/http"
	"net/url"
	"strings"
)

// found is false when the account does not live on the configured pds
func (x *Xrpc) pdsAccountEmail(did string) (email string, found bool, err error) {
	req, err := http.NewRequest(http.MethodGet, x.Config.Pds.Host+"/xrpc/com.atproto.admin.getAccountInfo?did="+url.QueryEscape(did), nil)
	if err != nil {
		return "", false, err
	}
	req.SetBasicAuth("admin", x.Config.Pds.AdminSecret)
	resp, err := pdsClient.Do(req)
	if err != nil {
		return "", false, err
	}
	defer resp.Body.Close()
	if resp.StatusCode == http.StatusBadRequest {
		return "", false, nil
	}
	if resp.StatusCode != http.StatusOK {
		return "", false, pdsError(resp, "get account info")
	}
	var info struct {
		Email string `json:"email"`
	}
	if err := json.NewDecoder(resp.Body).Decode(&info); err != nil {
		return "", false, fmt.Errorf("failed to decode account info response: %w", err)
	}
	return info.Email, true, nil
}

func (x *Xrpc) pdsUpdateAccountEmail(did, email string) error {
	resp, err := x.pdsRequest("com.atproto.admin.updateAccountEmail", map[string]string{"account": did, "email": email}, true)
	if err != nil {
		return err
	}
	defer resp.Body.Close()
	if resp.StatusCode != http.StatusOK {
		return pdsError(resp, "update account email")
	}
	return nil
}

// the returned func puts back the email the pds had, which may differ from deliberi's old primary
func (x *Xrpc) syncPdsEmail(did, addr string) (revert func(), err error) {
	noop := func() {}
	if !x.Config.SignupEnabled() {
		return noop, nil
	}
	prev, found, err := x.pdsAccountEmail(did)
	if err != nil || !found || strings.EqualFold(prev, addr) {
		return noop, err
	}
	if err := x.pdsUpdateAccountEmail(did, addr); err != nil {
		return noop, err
	}
	return func() {
		if err := x.pdsUpdateAccountEmail(did, prev); err != nil {
			x.Logger.Error("failed to restore PDS email", "err", err, "did", did)
		}
	}, nil
}
