// SPDX-FileCopyrightText: 2025-2026 Tangled Labs Oy
// SPDX-License-Identifier: LicenseRef-Tangled-Brand

package blog

import (
	"context"
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"regexp"
	"slices"
	"testing"

	"github.com/bluesky-social/indigo/atproto/atclient"
	"github.com/bluesky-social/indigo/atproto/syntax"
)

type fakePDS struct {
	puts    map[string]map[string]any
	deletes []string
	listed  map[string][]map[string]any
}

func (f *fakePDS) ServeHTTP(w http.ResponseWriter, r *http.Request) {
	switch r.URL.Path {
	case "/xrpc/com.atproto.repo.putRecord":
		var body struct {
			Repo       string         `json:"repo"`
			Collection string         `json:"collection"`
			Rkey       string         `json:"rkey"`
			Record     map[string]any `json:"record"`
		}
		json.NewDecoder(r.Body).Decode(&body)
		f.puts[body.Collection+"/"+body.Rkey] = body.Record
		json.NewEncoder(w).Encode(map[string]any{"uri": "at://x", "cid": "c"})
	case "/xrpc/com.atproto.repo.listRecords":
		if r.URL.Query().Get("cursor") != "" {
			json.NewEncoder(w).Encode(map[string]any{"records": []any{}})
			return
		}
		records := f.listed[r.URL.Query().Get("collection")]
		json.NewEncoder(w).Encode(map[string]any{"cursor": "next", "records": records})
	case "/xrpc/com.atproto.repo.deleteRecord":
		var body struct {
			Rkey string `json:"rkey"`
		}
		json.NewDecoder(r.Body).Decode(&body)
		f.deletes = append(f.deletes, body.Rkey)
		w.Write([]byte("{}"))
	default:
		http.NotFound(w, r)
	}
}

func listed(collection, rkey string, value map[string]any) map[string]any {
	return map[string]any{
		"uri":   "at://" + RepoDID + "/" + collection + "/" + rkey,
		"cid":   "c",
		"value": value,
	}
}

func TestPublish(t *testing.T) {
	posts, err := Posts("posts")
	if err != nil {
		t.Fatal(err)
	}
	posts[0].Meta.Announce = true

	unchanged := posts[1]
	pds := &fakePDS{
		puts: map[string]map[string]any{},
		listed: map[string][]map[string]any{
			publicationNSID: {listed(publicationNSID, publicationRkey, publicationRecord())},
			documentNSID: {
				listed(documentNSID, posts[0].DocumentRkey(), map[string]any{"site": PublicationURI()}),
				listed(documentNSID, unchanged.DocumentRkey(), documentRecord(unchanged)),
				listed(documentNSID, "3jzfcijpj2z2a", map[string]any{"site": PublicationURI() + "/"}),
				listed(documentNSID, "3jzfcijpj2z2b", map[string]any{"site": "https://elsewhere.example"}),
			},
		},
	}
	server := httptest.NewServer(pds)
	defer server.Close()

	if err := Publish(context.Background(), atclient.NewAPIClient(server.URL), posts); err != nil {
		t.Fatal(err)
	}

	if len(pds.puts) != len(posts)-1 {
		t.Fatalf("put %d records, want %d", len(pds.puts), len(posts)-1)
	}
	if _, put := pds.puts[publicationNSID+"/"+publicationRkey]; put {
		t.Error("rewrote the unchanged publication")
	}
	if _, put := pds.puts[documentNSID+"/"+unchanged.DocumentRkey()]; put {
		t.Errorf("rewrote the unchanged document %s", unchanged.Meta.Slug)
	}
	for _, p := range posts {
		if p.Meta.Slug == unchanged.Meta.Slug {
			continue
		}
		rkey := p.DocumentRkey()
		if _, err := syntax.ParseTID(rkey); err != nil {
			t.Errorf("post %s: %v", p.Meta.Slug, err)
		}
		doc := pds.puts[documentNSID+"/"+rkey]
		if doc["site"] != PublicationURI() || doc["path"] != "/"+p.Meta.Slug || doc["title"] != p.Meta.Title {
			t.Errorf("post %s: document %v", p.Meta.Slug, doc)
		}
		if _, tagged := doc["tags"]; tagged != p.Meta.Announce {
			t.Errorf("post %s: tags %v, announce %v", p.Meta.Slug, doc["tags"], p.Meta.Announce)
		}
	}

	if !slices.Equal(pds.deletes, []string{"3jzfcijpj2z2a"}) {
		t.Errorf("deleted %v, want only the stale document of this publication", pds.deletes)
	}
}

func TestPostsRejectsInvalidFrontmatter(t *testing.T) {
	for name, frontmatter := range map[string]string{
		"date": "slug: a\nrkey: 3mtafgz5k22x6\ndate: 2026-10-1\n",
		"rkey": "slug: a\ndate: 2026-10-01\n",
	} {
		dir := t.TempDir()
		if err := os.WriteFile(filepath.Join(dir, "a.md"), []byte("---\n"+frontmatter+"---\nbody\n"), 0o644); err != nil {
			t.Fatal(err)
		}
		if _, err := Posts(dir); err == nil {
			t.Errorf("accepted a post with an invalid %s", name)
		} else {
			t.Log(err)
		}
	}
}

func TestPublicationURLIsWhereThePostsAreServed(t *testing.T) {
	config, err := os.ReadFile("astro.config.mjs")
	if err != nil {
		t.Fatal(err)
	}
	site := regexp.MustCompile(`(?m)^\s*site: "([^"]+)"`).FindSubmatch(config)
	base := regexp.MustCompile(`(?m)^\s*(?:const )?base(?::| =) "([^"]+)"`).FindSubmatch(config)
	if site == nil || base == nil {
		t.Fatal("astro.config.mjs has no site or base")
	}
	if want := string(site[1]) + string(base[1]); publicationRecord()["url"] != want {
		t.Errorf("publication url %v, want %s", publicationRecord()["url"], want)
	}
}
