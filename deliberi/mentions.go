package deliberi

import "github.com/bluesky-social/indigo/atproto/syntax"

// mentionDids lists the accounts body's mentions bound when it was written,
// dropping the author and repeats. the writer resolved each @handle then, so a
// handle that has since moved still reaches the account it named, and an
// @handle in the text with no binding is not a mention
func mentionDids(authorDid string, body *markdownText) []string {
	if body == nil {
		return nil
	}
	var dids []string
	seen := map[string]struct{}{authorDid: {}}
	for _, m := range body.Mentions {
		if m.Type != mentionUserType {
			continue
		}
		did, err := syntax.ParseDID(m.Did)
		if err != nil {
			continue
		}
		if _, ok := seen[did.String()]; ok {
			continue
		}
		seen[did.String()] = struct{}{}
		dids = append(dids, did.String())
	}
	return dids
}
