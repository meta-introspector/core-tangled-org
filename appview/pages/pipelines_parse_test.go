package pages

import (
	"io"
	"log/slog"
	"testing"

	"tangled.org/core/appview/config"
	"tangled.org/core/idresolver"
)

func TestPipelinesTemplateParses(t *testing.T) {
	p := NewPages(&config.Config{}, idresolver.DefaultResolver(""), nil, nil, slog.New(slog.NewTextHandler(io.Discard, nil)))
	if _, err := p.rawParse("layouts/base", "layouts/repobase", "repo/pipelines/pipelines"); err != nil {
		t.Fatalf("parse pipelines template: %v", err)
	}
}
