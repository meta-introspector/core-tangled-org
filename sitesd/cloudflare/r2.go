package cloudflare

import (
	"bytes"
	"context"
	"fmt"
	"mime"
	"net/http"
	"path/filepath"
	"strings"

	"github.com/aws/aws-sdk-go-v2/aws"
	"github.com/aws/aws-sdk-go-v2/credentials"
	"github.com/aws/aws-sdk-go-v2/service/s3"

	"tangled.org/core/sitesd/config"
)

type Client struct {
	s3     *s3.Client
	cfAcct string
	bucket string
}

func New(c *config.Config) (*Client, error) {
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
	return cl != nil && cl.cfAcct != "" && cl.bucket != ""
}

func (cl *Client) SyncFiles(ctx context.Context, prefix string, files map[string][]byte) error {
	existingKeys, err := cl.listR2Objects(ctx, prefix)
	if err != nil {
		return fmt.Errorf("listing existing R2 objects: %w", err)
	}

	for relPath, content := range files {
		key := prefix + relPath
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

	for existingKey := range existingKeys {
		relPath := strings.TrimPrefix(existingKey, prefix)
		if _, kept := files[relPath]; !kept {
			if err := cl.deleteR2Object(ctx, existingKey); err != nil {
				return fmt.Errorf("deleting orphan %q: %w", existingKey, err)
			}
		}
	}

	return nil
}

func (cl *Client) DeleteFiles(ctx context.Context, prefix string) error {
	keys, err := cl.listR2Objects(ctx, prefix)
	if err != nil {
		return fmt.Errorf("listing R2 objects for deletion: %w", err)
	}
	for key := range keys {
		if err := cl.deleteR2Object(ctx, key); err != nil {
			return fmt.Errorf("deleting %q: %w", key, err)
		}
	}
	return nil
}

func (cl *Client) listR2Objects(ctx context.Context, prefix string) (map[string]struct{}, error) {
	keys := make(map[string]struct{})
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
				keys[*obj.Key] = struct{}{}
			}
		}

		if !aws.ToBool(out.IsTruncated) {
			break
		}
		continuationToken = out.NextContinuationToken
	}

	return keys, nil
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
