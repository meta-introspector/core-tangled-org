package deliberi

import (
	"context"
	"strings"

	"github.com/yuin/goldmark"
	"github.com/yuin/goldmark/ast"
	"github.com/yuin/goldmark/text"

	deldb "tangled.org/core/deliberi/db"
	markupext "tangled.org/core/deliberi/markup"
)

var mentionParser = goldmark.New(goldmark.WithExtensions(markupext.AtExt))

func extractMentionHandles(body string) []string {
	if body == "" {
		return nil
	}

	doc := mentionParser.Parser().Parse(text.NewReader([]byte(body)))

	var handles []string
	seen := make(map[string]struct{})
	_ = ast.Walk(doc, func(n ast.Node, entering bool) (ast.WalkStatus, error) {
		if !entering || n.Kind() != markupext.KindAt {
			return ast.WalkContinue, nil
		}
		handle := n.(*markupext.AtNode).Handle
		if _, ok := seen[handle]; ok {
			return ast.WalkContinue, nil
		}
		seen[handle] = struct{}{}
		handles = append(handles, handle)
		return ast.WalkContinue, nil
	})
	return handles
}

// mentionDids resolves the @handles in body to DIDs, dropping the author and
// any handle that fails to resolve.
func (i *Ingester) mentionDids(ctx context.Context, repoDid, authorDid, body string) []string {
	handles := extractMentionHandles(body)
	if len(handles) == 0 {
		return nil
	}

	resolve := i.resolveMention
	if i.private(repoDid) {
		resolve = i.memberMentions(ctx, repoDid)
	}

	var dids []string
	for _, handle := range handles {
		if did := resolve(ctx, handle); did != "" && did != authorDid {
			dids = append(dids, did)
		}
	}
	return dids
}

func (i *Ingester) resolveMention(ctx context.Context, handle string) string {
	id, err := i.idResolver.ResolveIdent(ctx, handle)
	if err != nil {
		i.logger.Warn("resolving mention", "err", err, "handle", handle)
		return ""
	}
	return id.DID.String()
}

// never look up non-member handles because that hits their domain
func (i *Ingester) memberMentions(ctx context.Context, repoDid string) func(context.Context, string) string {
	members, err := deldb.ListMembers(i.db, repoDid)
	if err != nil {
		i.logger.Warn("listing members to match mentions", "err", err, "repoDid", repoDid)
	}
	byHandle := make(map[string]string, len(members))
	for _, id := range i.idResolver.ResolveIdents(ctx, members) {
		if id != nil && !id.Handle.IsInvalidHandle() {
			byHandle[id.Handle.Normalize().String()] = id.DID.String()
		}
	}
	return func(_ context.Context, handle string) string {
		return byHandle[strings.ToLower(handle)]
	}
}
