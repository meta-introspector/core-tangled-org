package deliberi

import (
	"bytes"
	"html/template"
	"strings"

	"github.com/yuin/goldmark"
	"github.com/yuin/goldmark/ast"
	"github.com/yuin/goldmark/extension"
	"github.com/yuin/goldmark/parser"
	"github.com/yuin/goldmark/text"
	"github.com/yuin/goldmark/util"

	markupext "tangled.org/core/deliberi/markup"
)

// goldmark's default renderer drops raw html and dangerous link schemes, so
// its output is safe to hand to the html template as is
func newEmailMarkdown(baseURL string) goldmark.Markdown {
	return goldmark.New(
		goldmark.WithExtensions(extension.GFM, markupext.NewAtExt(baseURL)),
		goldmark.WithParserOptions(parser.WithASTTransformers(
			util.Prioritized(absoluteLinks(baseURL), 100),
		)),
	)
}

// a mail client has no page to resolve "/owner/repo" against
type absoluteLinks string

func (base absoluteLinks) Transform(doc *ast.Document, _ text.Reader, _ parser.Context) {
	absolute := func(dest []byte) []byte {
		if len(dest) > 0 && dest[0] == '/' && !bytes.HasPrefix(dest, []byte("//")) {
			return append([]byte(base), dest...)
		}
		return dest
	}
	_ = ast.Walk(doc, func(n ast.Node, entering bool) (ast.WalkStatus, error) {
		if !entering {
			return ast.WalkContinue, nil
		}
		switch n := n.(type) {
		case *ast.Link:
			n.Destination = absolute(n.Destination)
		case *ast.Image:
			n.Destination = absolute(n.Destination)
		}
		return ast.WalkContinue, nil
	})
}

// mail clients ignore stylesheets, so the tags goldmark emits get inline
// styles. user text can't produce these tags: it is escaped, and raw html dropped
var emailMarkdownStyles = strings.NewReplacer(
	"<p>", `<p style="margin:0 0 8px 0;">`,
	"<pre>", `<pre style="margin:0 0 8px 0;padding:12px;background-color:#f5f5f5;border-radius:6px;overflow-x:auto;font-size:13px;line-height:20px;">`,
	"<code>", `<code style="font-family:ui-monospace,SFMono-Regular,Menlo,Consolas,monospace;font-size:13px;">`,
	"<code class=", `<code style="font-family:ui-monospace,SFMono-Regular,Menlo,Consolas,monospace;font-size:13px;" class=`,
	"<blockquote>", `<blockquote style="margin:0 0 8px 0;padding:0 12px;border-left:3px solid #e5e5e5;color:#525252;">`,
	"<img ", `<img style="max-width:100%;" `,
	"<table>", `<table style="border-collapse:collapse;margin:0 0 8px 0;">`,
	"<th>", `<th style="border:1px solid #e5e5e5;padding:4px 8px;">`,
	"<td>", `<td style="border:1px solid #e5e5e5;padding:4px 8px;">`,
)

func (d *Dispatcher) renderBody(markdown string) (template.HTML, error) {
	if strings.TrimSpace(markdown) == "" {
		return "", nil
	}
	var buf bytes.Buffer
	if err := d.markdown.Convert([]byte(markdown), &buf); err != nil {
		return "", err
	}
	return template.HTML(emailMarkdownStyles.Replace(buf.String())), nil
}
