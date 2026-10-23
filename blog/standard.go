package blog

import (
	"context"
	"encoding/json"
	"fmt"
	"html/template"
	"reflect"
	"strings"

	"github.com/bluesky-social/indigo/atproto/atclient"
	"github.com/bluesky-social/indigo/atproto/syntax"
)

const (
	RepoDID         = "did:plc:wshs7t2adsemcrrd4snkeqli"
	BaseURL         = "https://blog.tangled.org"
	publicationRkey = "3myiuoozs2222"

	publicationNSID = "site.standard.publication"
	documentNSID    = "site.standard.document"
)

func PublicationURI() string {
	return fmt.Sprintf("at://%s/%s/%s", RepoDID, publicationNSID, publicationRkey)
}

func (p Post) DocumentRkey() string {
	return p.Meta.Rkey
}

func (p Post) DocumentURI() template.URL {
	return template.URL(fmt.Sprintf("at://%s/%s/%s", RepoDID, documentNSID, p.DocumentRkey()))
}

func publicationRecord() map[string]any {
	return map[string]any{
		"$type": publicationNSID,
		"url":   BaseURL,
		"name":  "The Tangled Blog",
	}
}

func documentRecord(p Post) map[string]any {
	record := map[string]any{
		"$type":       documentNSID,
		"site":        PublicationURI(),
		"path":        "/" + p.Meta.Slug,
		"title":       p.Meta.Title,
		"publishedAt": p.ParsedDate().Format(syntax.AtprotoDatetimeLayout),
	}
	if p.Meta.Subtitle != "" {
		record["description"] = p.Meta.Subtitle
	}
	if p.Meta.Announce {
		record["tags"] = []string{"announcement"}
	}
	return record
}

func putRecord(ctx context.Context, c *atclient.APIClient, collection, rkey string, record map[string]any) error {
	return c.Post(ctx, "com.atproto.repo.putRecord", map[string]any{
		"repo":       RepoDID,
		"collection": collection,
		"rkey":       rkey,
		"record":     record,
	}, nil)
}

type listRecordsOutput struct {
	Cursor  string `json:"cursor"`
	Records []struct {
		URI   string         `json:"uri"`
		Value map[string]any `json:"value"`
	} `json:"records"`
}

func listRecords(ctx context.Context, c *atclient.APIClient, collection string) (map[string]map[string]any, error) {
	records := map[string]map[string]any{}
	cursor := ""
	for {
		params := map[string]any{"repo": RepoDID, "collection": collection, "limit": 100}
		if cursor != "" {
			params["cursor"] = cursor
		}
		var out listRecordsOutput
		if err := c.Get(ctx, "com.atproto.repo.listRecords", params, &out); err != nil {
			return nil, err
		}
		for _, r := range out.Records {
			uri, err := syntax.ParseATURI(r.URI)
			if err != nil {
				return nil, err
			}
			records[uri.RecordKey().String()] = r.Value
		}
		if out.Cursor == "" || len(out.Records) == 0 {
			return records, nil
		}
		cursor = out.Cursor
	}
}

func sameRecord(published, record map[string]any) bool {
	if published == nil {
		return false
	}
	data, err := json.Marshal(record)
	if err != nil {
		return false
	}
	var normalized map[string]any
	if err := json.Unmarshal(data, &normalized); err != nil {
		return false
	}
	return reflect.DeepEqual(published, normalized)
}

func Publish(ctx context.Context, c *atclient.APIClient, posts []Post) error {
	current := make(map[string]bool, len(posts))
	for _, p := range posts {
		rkey := p.DocumentRkey()
		if current[rkey] {
			return fmt.Errorf("post %s: record key %s collides with another post", p.Meta.Slug, rkey)
		}
		current[rkey] = true
	}

	publications, err := listRecords(ctx, c, publicationNSID)
	if err != nil {
		return fmt.Errorf("listing publications: %w", err)
	}
	if !sameRecord(publications[publicationRkey], publicationRecord()) {
		if err := putRecord(ctx, c, publicationNSID, publicationRkey, publicationRecord()); err != nil {
			return fmt.Errorf("putting publication: %w", err)
		}
	}

	documents, err := listRecords(ctx, c, documentNSID)
	if err != nil {
		return fmt.Errorf("listing documents: %w", err)
	}
	for _, p := range posts {
		record := documentRecord(p)
		if sameRecord(documents[p.DocumentRkey()], record) {
			continue
		}
		if err := putRecord(ctx, c, documentNSID, p.DocumentRkey(), record); err != nil {
			return fmt.Errorf("putting document %s: %w", p.Meta.Slug, err)
		}
	}

	for rkey, value := range documents {
		site, _ := value["site"].(string)
		if current[rkey] || strings.TrimRight(site, "/") != PublicationURI() {
			continue
		}
		if err := c.Post(ctx, "com.atproto.repo.deleteRecord", map[string]any{
			"repo":       RepoDID,
			"collection": documentNSID,
			"rkey":       rkey,
		}, nil); err != nil {
			return fmt.Errorf("deleting document %s: %w", rkey, err)
		}
	}
	return nil
}
