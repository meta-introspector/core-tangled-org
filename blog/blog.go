// SPDX-FileCopyrightText: 2025-2026 Tangled Labs Oy
// SPDX-License-Identifier: LicenseRef-Tangled-Brand

// Package blog embeds the blog's posts and publishes them as standard.site
// records. The site itself is an Astro project in this directory (see
// nix/pkgs/blog.nix); the appview reads the posts' frontmatter for the
// announcements on its home page, and `blog publish` (cmd/blog) mirrors them
// to the PDS.
package blog

import (
	"bytes"
	"cmp"
	"embed"
	"fmt"
	"io/fs"
	"os"
	"slices"
	"strings"
	"time"

	"github.com/adrg/frontmatter"
	"github.com/bluesky-social/indigo/atproto/syntax"
)

//go:embed posts
var PostsFS embed.FS

type Author struct {
	Name   string `yaml:"name"`
	Email  string `yaml:"email"`
	Handle string `yaml:"handle"`
}

type PostMeta struct {
	Slug     string   `yaml:"slug"`
	Rkey     string   `yaml:"rkey"`
	Title    string   `yaml:"title"`
	Subtitle string   `yaml:"subtitle"`
	Date     string   `yaml:"date"`
	Authors  []Author `yaml:"authors"`
	Image    string   `yaml:"image"`
	Draft    bool     `yaml:"draft"`
	Announce bool     `yaml:"announce"`
}

type Post struct {
	Meta PostMeta
}

func (p Post) ParsedDate() time.Time {
	t, _ := time.Parse("2006-01-02", p.Meta.Date)
	return t
}

// Posts parses the frontmatter of every non-draft post, sorted newest-first.
func Posts(postsDir string) ([]Post, error) {
	fsys := os.DirFS(postsDir)

	entries, err := fs.ReadDir(fsys, ".")
	if err != nil {
		return nil, err
	}

	var posts []Post
	for _, entry := range entries {
		if entry.IsDir() || !(strings.HasSuffix(entry.Name(), ".md") || strings.HasSuffix(entry.Name(), ".mdx")) {
			continue
		}

		data, err := fs.ReadFile(fsys, entry.Name())
		if err != nil {
			return nil, err
		}

		var meta PostMeta
		if _, err := frontmatter.Parse(bytes.NewReader(data), &meta); err != nil {
			return nil, err
		}

		if meta.Draft {
			continue
		}

		if _, err := time.Parse("2006-01-02", meta.Date); err != nil {
			return nil, fmt.Errorf("post %s: date %q is not YYYY-MM-DD: %w", entry.Name(), meta.Date, err)
		}
		if _, err := syntax.ParseTID(meta.Rkey); err != nil {
			return nil, fmt.Errorf("post %s: rkey %q is not a TID, add \"rkey: %s\" to its frontmatter", entry.Name(), meta.Rkey, syntax.NewTIDNow(0))
		}

		posts = append(posts, Post{Meta: meta})
	}

	slices.SortFunc(posts, func(a, b Post) int {
		return cmp.Compare(b.Meta.Date, a.Meta.Date)
	})

	return posts, nil
}
