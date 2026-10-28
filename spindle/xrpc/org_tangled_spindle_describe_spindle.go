package xrpc

import (
	"net/http"

	"tangled.org/core/api/org_tangled"
)

const wireVersion = "v1.16.1"

func (x *Xrpc) handleOrgTangledSpindleDescribeSpindle(w http.ResponseWriter, r *http.Request) {
	var links org_tangled.SpindleDescribeSpindle_Links
	if p := x.Config.Links.PrivacyPolicy; p != "" {
		links.PrivacyPolicy = &p
	}
	if t := x.Config.Links.TermsOfService; t != "" {
		links.TermsOfService = &t
	}
	email := x.Config.Contact.Email
	x.writeResponse(w, r, http.StatusOK, org_tangled.SpindleDescribeSpindle_Output{
		Did:          x.Config.Server.Did().String(),
		Version:      wireVersion,
		Capabilities: []string{"tangled1.0"},
		Links:        &links,
		Contact:      &org_tangled.SpindleDescribeSpindle_Contact{Email: &email},
	})
}
