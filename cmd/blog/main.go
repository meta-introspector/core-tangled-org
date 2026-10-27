// Command blog publishes the blog's posts as standard.site records on the
// Tangled PDS. The site itself is built by Astro (nix/pkgs/blog.nix).
package main

import (
	"context"
	"fmt"
	"os"

	"github.com/bluesky-social/indigo/atproto/atclient"
	"github.com/bluesky-social/indigo/atproto/identity"
	"github.com/bluesky-social/indigo/atproto/syntax"

	"tangled.org/core/blog"
	tlog "tangled.org/core/log"
)

const postsDir = "blog/posts"

func main() {
	if len(os.Args) < 2 || os.Args[1] != "publish" {
		fmt.Fprintln(os.Stderr, "usage: blog publish")
		os.Exit(1)
	}

	logger := tlog.New("blog")
	if err := runPublish(context.Background()); err != nil {
		logger.Error("publish failed", "err", err)
		os.Exit(1)
	}
}

func runPublish(ctx context.Context) error {
	password := os.Getenv("BLOG_APP_PASSWORD")
	if password == "" {
		return fmt.Errorf("BLOG_APP_PASSWORD is not set")
	}

	posts, err := blog.Posts(postsDir)
	if err != nil {
		return fmt.Errorf("parsing posts: %w", err)
	}

	client, err := atclient.LoginWithPassword(ctx, identity.DefaultDirectory(), syntax.AtIdentifier(blog.RepoDID), password, "", nil)
	if err != nil {
		return fmt.Errorf("logging in: %w", err)
	}

	return blog.Publish(ctx, client, posts)
}
