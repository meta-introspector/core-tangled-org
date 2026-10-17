// Package blog embeds the blog's posts. The site itself is an Astro project in
// this directory (see nix/pkgs/blog.nix); the appview reads the posts'
// frontmatter for the announcements on its home page.
package blog

import "embed"

//go:embed posts
var PostsFS embed.FS
