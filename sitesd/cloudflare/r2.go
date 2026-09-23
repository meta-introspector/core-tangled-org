package cloudflare

import (
	"bytes"
	"context"
	"crypto/md5"
	"encoding/hex"
	"encoding/json"
	"fmt"
	"io"
	"mime"
	"net"
	"net/http"
	"net/url"
	"path/filepath"
	"strings"

	"github.com/aws/aws-sdk-go-v2/aws"
	"github.com/aws/aws-sdk-go-v2/credentials"
	"github.com/aws/aws-sdk-go-v2/service/s3"

	"tangled.org/core/sitesd/config"
)

type Client struct {
	bridgeURL   string
	bridgeToken string
	http        *http.Client
	s3          *s3.Client
	cfAcct      string
	bucket      string
}

func New(c *config.Config) (*Client, error) {
	if c.Cloudflare.R2.BridgeURL != "" || c.Cloudflare.R2.BridgeToken != "" {
		bridge, err := url.Parse(c.Cloudflare.R2.BridgeURL)
		ip := net.ParseIP(bridgeHostname(bridge))
		localHost := bridge != nil && (bridge.Hostname() == "sites" || bridge.Hostname() == "localhost" || (ip != nil && ip.IsLoopback()))
		if !c.Core.Dev || c.Cloudflare.R2.BridgeURL == "" || c.Cloudflare.R2.BridgeToken == "" || c.Cloudflare.R2.Bucket != "tangled-sites" || err != nil || bridge.Scheme != "http" || !localHost {
			return nil, fmt.Errorf("local R2 bridge requires dev mode, local HTTP URL, token, and tangled-sites bucket")
		}
		return &Client{bridgeURL: strings.TrimRight(c.Cloudflare.R2.BridgeURL, "/"), bridgeToken: c.Cloudflare.R2.BridgeToken, http: &http.Client{}, bucket: c.Cloudflare.R2.Bucket}, nil
	}
	if c.Cloudflare.AccountId == "" {
		return &Client{}, nil
	}

	r2Endpoint := fmt.Sprintf("https://%s.r2.cloudflarestorage.com", c.Cloudflare.AccountId)

	s3Client := s3.New(s3.Options{
		BaseEndpoint: aws.String(r2Endpoint),
		Region:       "auto",
		Credentials: credentials.NewStaticCredentialsProvider(
			c.Cloudflare.R2.AccessKeyID,
			c.Cloudflare.R2.SecretAccessKey,
			"",
		),
		UsePathStyle: true,
	})

	return &Client{
		s3:     s3Client,
		cfAcct: c.Cloudflare.AccountId,
		bucket: c.Cloudflare.R2.Bucket,
	}, nil
}

func (cl *Client) Enabled() bool {
	return cl != nil && cl.bucket != "" && (cl.bridgeURL != "" || cl.cfAcct != "")
}

// SyncFiles makes prefix match files. appview/cloudflare/r2.go is the sibling copy.
func (cl *Client) SyncFiles(ctx context.Context, prefix string, files map[string][]byte) error {
	if cl.bridgeURL != "" {
		return cl.syncBridge(ctx, prefix, files)
	}
	existing, err := cl.listR2Objects(ctx, prefix)
	if err != nil {
		return fmt.Errorf("listing existing R2 objects: %w", err)
	}

	for relPath, content := range files {
		key := prefix + relPath
		if meta, ok := existing[key]; ok && meta.unchanged(content) {
			// a skip freezes ContentType: type changes need content changes
			continue
		}
		_, err := cl.s3.PutObject(ctx, &s3.PutObjectInput{
			Bucket:      aws.String(cl.bucket),
			Key:         aws.String(key),
			Body:        bytes.NewReader(content),
			ContentType: aws.String(DetectContentType(relPath, content)),
		})
		if err != nil {
			return fmt.Errorf("uploading %q: %w", key, err)
		}
	}

	for existingKey := range existing {
		relPath := strings.TrimPrefix(existingKey, prefix)
		if _, kept := files[relPath]; !kept {
			if err := cl.deleteR2Object(ctx, existingKey); err != nil {
				return fmt.Errorf("deleting orphan %q: %w", existingKey, err)
			}
		}
	}

	return nil
}

func bridgeHostname(u *url.URL) string {
	if u == nil {
		return ""
	}
	return u.Hostname()
}

type bridgeObject struct {
	Key  string `json:"key"`
	Size int64  `json:"size"`
	ETag string `json:"etag"`
}

func (cl *Client) bridgeRequest(ctx context.Context, method, suffix string, body io.Reader, contentType string) (*http.Response, error) {
	req, err := http.NewRequestWithContext(ctx, method, cl.bridgeURL+suffix, body)
	if err != nil {
		return nil, err
	}
	req.Header.Set("Authorization", "Bearer "+cl.bridgeToken)
	if contentType != "" {
		req.Header.Set("Content-Type", contentType)
	}
	return cl.http.Do(req)
}

func (cl *Client) syncBridge(ctx context.Context, prefix string, files map[string][]byte) error {
	resp, err := cl.bridgeRequest(ctx, http.MethodGet, "?prefix="+url.QueryEscape(prefix), nil, "")
	if err != nil {
		return err
	}
	defer resp.Body.Close()
	if resp.StatusCode != http.StatusOK {
		return fmt.Errorf("listing bridge objects: %s", resp.Status)
	}
	var listed []bridgeObject
	if err := json.NewDecoder(resp.Body).Decode(&listed); err != nil {
		return err
	}
	existing := make(map[string]objectMeta, len(listed))
	for _, o := range listed {
		existing[o.Key] = objectMeta{size: o.Size, etag: o.ETag}
	}
	for rel, data := range files {
		key := prefix + rel
		if m, ok := existing[key]; ok && m.unchanged(data) {
			continue
		}
		r, e := cl.bridgeRequest(ctx, http.MethodPut, "?key="+url.QueryEscape(key), bytes.NewReader(data), DetectContentType(rel, data))
		if e != nil {
			return e
		}
		r.Body.Close()
		if r.StatusCode/100 != 2 {
			return fmt.Errorf("uploading %q: %s", key, r.Status)
		}
	}
	for key := range existing {
		if _, ok := files[strings.TrimPrefix(key, prefix)]; !ok {
			r, e := cl.bridgeRequest(ctx, http.MethodDelete, "?key="+url.QueryEscape(key), nil, "")
			if e != nil {
				return e
			}
			r.Body.Close()
			if r.StatusCode/100 != 2 {
				return fmt.Errorf("deleting %q: %s", key, r.Status)
			}
		}
	}
	return nil
}

type objectMeta struct {
	size int64
	etag string
}

func (m objectMeta) unchanged(content []byte) bool {
	if m.size != int64(len(content)) {
		return false
	}
	// multipart objects etag as "<md5>-<parts>": no comparable digest
	sum := md5.Sum(content)
	return strings.EqualFold(strings.Trim(m.etag, "\""), hex.EncodeToString(sum[:]))
}

func (cl *Client) listR2Objects(ctx context.Context, prefix string) (map[string]objectMeta, error) {
	objects := make(map[string]objectMeta)
	var continuationToken *string

	for {
		out, err := cl.s3.ListObjectsV2(ctx, &s3.ListObjectsV2Input{
			Bucket:            aws.String(cl.bucket),
			Prefix:            aws.String(prefix),
			ContinuationToken: continuationToken,
		})
		if err != nil {
			return nil, err
		}

		for _, obj := range out.Contents {
			if obj.Key != nil {
				objects[*obj.Key] = objectMeta{
					size: aws.ToInt64(obj.Size),
					etag: aws.ToString(obj.ETag),
				}
			}
		}

		if !aws.ToBool(out.IsTruncated) {
			break
		}
		continuationToken = out.NextContinuationToken
	}

	return objects, nil
}

func (cl *Client) deleteR2Object(ctx context.Context, key string) error {
	_, err := cl.s3.DeleteObject(ctx, &s3.DeleteObjectInput{
		Bucket: aws.String(cl.bucket),
		Key:    aws.String(key),
	})
	return err
}

func DetectContentType(relPath string, content []byte) string {
	if ext := filepath.Ext(relPath); ext != "" {
		if mt := mime.TypeByExtension(ext); mt != "" {
			return mt
		}
	}

	sniff := content
	if len(sniff) > 512 {
		sniff = sniff[:512]
	}
	return http.DetectContentType(sniff)
}
