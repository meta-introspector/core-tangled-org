package blog

import (
	"bytes"
	"cmp"
	"embed"
	"fmt"
	"html/template"
	"io"
	"io/fs"
	"os"
	"slices"
	"strings"
	"time"

	"github.com/adrg/frontmatter"
	"github.com/bluesky-social/indigo/atproto/syntax"
	"github.com/gorilla/feeds"

	"tangled.org/core/appview/pages"
	"tangled.org/core/appview/pages/markup"
	textension "tangled.org/core/appview/pages/markup/extension"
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
	Body template.HTML
}

func (p Post) ParsedDate() time.Time {
	t, _ := time.Parse("2006-01-02", p.Meta.Date)
	return t
}

type indexParams struct {
	LoggedInUser   any
	Posts          []Post
	Featured       []Post
	PublicationURI template.URL
}

type postParams struct {
	LoggedInUser any
	Post         Post
}

// Posts parses and returns all non-draft posts sorted newest-first.
func Posts(postsDir string) ([]Post, error) {
	return parsePosts(postsDir, false)
}

// AllPosts parses and returns all posts including drafts, sorted newest-first.
func AllPosts(postsDir string) ([]Post, error) {
	return parsePosts(postsDir, true)
}

func parsePosts(postsDir string, includeDrafts bool) ([]Post, error) {
	fsys := os.DirFS(postsDir)

	entries, err := fs.ReadDir(fsys, ".")
	if err != nil {
		return nil, err
	}

	rctx := &markup.RenderContext{
		RendererType: markup.RendererTypeDefault,
	}
	var posts []Post
	for _, entry := range entries {
		if entry.IsDir() || !strings.HasSuffix(entry.Name(), ".md") {
			continue
		}

		data, err := fs.ReadFile(fsys, entry.Name())
		if err != nil {
			return nil, err
		}

		var meta PostMeta
		rest, err := frontmatter.Parse(bytes.NewReader(data), &meta)
		if err != nil {
			return nil, err
		}

		if meta.Draft && !includeDrafts {
			continue
		}

		if _, err := time.Parse("2006-01-02", meta.Date); err != nil {
			return nil, fmt.Errorf("post %s: date %q is not YYYY-MM-DD: %w", entry.Name(), meta.Date, err)
		}
		if _, err := syntax.ParseTID(meta.Rkey); err != nil {
			return nil, fmt.Errorf("post %s: rkey %q is not a TID, add \"rkey: %s\" to its frontmatter", entry.Name(), meta.Rkey, syntax.NewTIDNow(0))
		}

		htmlStr := rctx.RenderMarkdownWith(string(rest), markup.NewMarkdownWith("", textension.Dashes))

		posts = append(posts, Post{
			Meta: meta,
			Body: template.HTML(htmlStr),
		})
	}

	slices.SortFunc(posts, func(a, b Post) int {
		return cmp.Compare(b.Meta.Date, a.Meta.Date)
	})

	return posts, nil
}

func postURL(baseURL string, p Post) string {
	return strings.TrimRight(baseURL, "/") + "/" + p.Meta.Slug
}

func authorNames(p Post) string {
	var names strings.Builder
	for i, a := range p.Meta.Authors {
		if i > 0 {
			names.WriteString(" & ")
		}
		names.WriteString(a.Name)
	}
	return names.String()
}

func AtomFeed(posts []Post, baseURL string) (string, error) {
	feed := &feeds.Feed{
		Title:   "The Tangled Blog",
		Link:    &feeds.Link{Href: baseURL},
		Author:  &feeds.Author{Name: "Tangled"},
		Created: time.Now(),
	}

	for _, p := range posts {
		feed.Items = append(feed.Items, &feeds.Item{
			Title:       p.Meta.Title,
			Link:        &feeds.Link{Href: postURL(baseURL, p)},
			Description: p.Meta.Subtitle,
			Author:      &feeds.Author{Name: authorNames(p)},
			Created:     p.ParsedDate(),
		})
	}

	return feed.ToAtom()
}

func JSONFeed(posts []Post, baseURL string) (string, error) {
	feed := &feeds.JSONFeed{
		Version:     "https://jsonfeed.org/version/1.1",
		Title:       "The Tangled Blog",
		HomePageUrl: baseURL,
		Authors:     []*feeds.JSONAuthor{{Name: "Tangled"}},
	}
	for _, p := range posts {
		url := postURL(baseURL, p)
		published := p.ParsedDate()
		item := &feeds.JSONItem{
			Id:            url,
			Url:           url,
			Title:         p.Meta.Title,
			Summary:       p.Meta.Subtitle,
			ContentText:   p.Meta.Subtitle,
			Image:         p.Meta.Image,
			PublishedDate: &published,
			Authors:       []*feeds.JSONAuthor{{Name: authorNames(p)}},
		}
		if p.Meta.Announce {
			item.Tags = []string{"announcement"}
		}
		feed.Items = append(feed.Items, item)
	}
	return feed.ToJSON()
}

// parseLayout builds a template set from the appview's fragments together with
// the blog's own layouts, fragments, and the given page template (relative to
// templatesDir). The result is ready to ExecuteTemplate with "layouts/blogbase".
func parseLayout(p *pages.Pages, templatesDir, page string) (*template.Template, error) {
	fragmentPaths, err := p.FragmentPaths()
	if err != nil {
		return nil, err
	}

	tpl, err := template.New("layouts/blogbase").
		Funcs(p.FuncMap()).
		ParseFS(p.EmbedFS(), fragmentPaths...)
	if err != nil {
		return nil, err
	}

	extraFS := os.DirFS(templatesDir)
	err = fs.WalkDir(extraFS, ".", func(path string, d fs.DirEntry, err error) error {
		if err != nil {
			return err
		}
		if d.IsDir() || !strings.HasSuffix(path, ".html") {
			return nil
		}
		// only the requested page, plus shared layouts and fragments
		if path != page && !strings.Contains(path, "fragments/") && !strings.Contains(path, "layouts/") {
			return nil
		}
		data, err := fs.ReadFile(extraFS, path)
		if err != nil {
			return err
		}
		if _, err = tpl.New(path).Parse(string(data)); err != nil {
			return err
		}
		return nil
	})
	if err != nil {
		return nil, err
	}

	return tpl, nil
}

// RenderIndex renders the blog index page to w.
func RenderIndex(p *pages.Pages, templatesDir string, posts []Post, w io.Writer) error {
	tpl, err := parseLayout(p, templatesDir, "index.html")
	if err != nil {
		return err
	}
	var featured []Post
	for _, post := range posts {
		if post.Meta.Image != "" {
			featured = append(featured, post)
			if len(featured) == 3 {
				break
			}
		}
	}
	return tpl.ExecuteTemplate(w, "layouts/blogbase", indexParams{Posts: posts, Featured: featured, PublicationURI: template.URL(PublicationURI())})
}

// RenderPost renders a single blog post page to w.
func RenderPost(p *pages.Pages, templatesDir string, post Post, w io.Writer) error {
	tpl, err := parseLayout(p, templatesDir, "post.html")
	if err != nil {
		return err
	}
	return tpl.ExecuteTemplate(w, "layouts/blogbase", postParams{Post: post})
}
