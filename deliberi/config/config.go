package config

import (
	"context"
	"fmt"
	"net/url"

	"github.com/bluesky-social/indigo/atproto/syntax"
	"github.com/sethvargo/go-envconfig"
)

type Config struct {
	ListenAddr string `env:"DELIBERI_LISTEN_ADDR, default=0.0.0.0:6565"`

	// public hostname; derives deliberi's did:web, the audience for service auth
	Hostname string `env:"DELIBERI_HOSTNAME, required"`

	DbPath string `env:"DELIBERI_DB_PATH, default=deliberi.db"`

	PlcUrl            string `env:"DELIBERI_PLC_URL, default=https://plc.directory"`
	JetstreamEndpoint string `env:"DELIBERI_JETSTREAM_ENDPOINT, default=wss://index.tangled.network/subscribe"`

	// listRecipients subscriber fan-out; plain internal xrpc, no auth
	BobbinApiUrl string `env:"DELIBERI_BOBBIN_API_URL, default=https://api.tangled.org"`

	BaseURL string `env:"DELIBERI_BASE_URL, default=https://tangled.org"`

	ServicePrivateKey string `env:"DELIBERI_SERVICE_PRIVATE_KEY"`
	MirrorDid         string `env:"DELIBERI_MIRROR_DID"`
	MirrorUrl         string `env:"DELIBERI_MIRROR_URL"`
	PocketUrl         string `env:"DELIBERI_POCKET_URL"`
	NotifyEndpoint    string `env:"DELIBERI_NOTIFY_ENDPOINT"`
	// the web's POCKET_SERVICE_DID, which pocket keeps owners' declarations under
	PocketServiceDid string `env:"DELIBERI_POCKET_SERVICE_DID, default=did:web:tangled.org"`

	Pds     PdsConfig     `env:",prefix=DELIBERI_PDS_"`
	Resend  ResendConfig  `env:",prefix=DELIBERI_RESEND_"`
	Posthog PosthogConfig `env:",prefix=DELIBERI_POSTHOG_"`

	// optional; any unset leaves the KV cache client nil
	CloudflareAccountID string `env:"CLOUDFLARE_ACCOUNT_ID"`
	KvApiToken          string `env:"DELIBERI_KV_API_TOKEN"`
	KvNamespaceID       string `env:"DELIBERI_KV_NAMESPACE_ID"`

	TurnstileSecretKey string   `env:"DELIBERI_TURNSTILE_SECRET_KEY"`
	TurnstileVerifyURL string   `env:"DELIBERI_TURNSTILE_VERIFY_URL, default=https://challenges.cloudflare.com/turnstile/v0/siteverify"`
	TrustedServiceDIDs []string `env:"DELIBERI_TRUSTED_SERVICE_DIDS"`

	Dev           bool   `env:"DELIBERI_DEV, default=false"`
	IngestedToken string `env:"DELIBERI_INGESTED_TOKEN"`
}

type PdsConfig struct {
	Host        string `env:"HOST, default=https://tngl.sh"`
	UserDomain  string `env:"USER_DOMAIN, default=.tngl.sh"`
	AdminSecret string `env:"ADMIN_SECRET"`
}

type ResendConfig struct {
	ApiKey              string `env:"API_KEY"`
	SentFrom            string `env:"SENT_FROM, default=noreply@notifs.tangled.sh"`
	AssetsURL           string `env:"ASSETS_URL, default=https://assets.tangled.network/email/"`
	NewsletterSegmentId string `env:"NEWSLETTER_SEGMENT_ID"`
}

// an empty api key turns analytics off
type PosthogConfig struct {
	ApiKey   string `env:"API_KEY"`
	Endpoint string `env:"ENDPOINT, default=https://eu.i.posthog.com"`
	Env      string `env:"ENV, default=dev"`
}

func (c *Config) SignupEnabled() bool {
	return c.Pds.AdminSecret != ""
}

func (c *Config) TrustsService(did string) bool {
	for _, trusted := range c.TrustedServiceDIDs {
		if did == trusted {
			return true
		}
	}
	return false
}

func Load(ctx context.Context) (*Config, error) {
	var cfg Config
	if err := envconfig.Process(ctx, &cfg); err != nil {
		return nil, err
	}
	for i, value := range cfg.TrustedServiceDIDs {
		did, err := syntax.ParseDID(value)
		if err != nil {
			return nil, fmt.Errorf("DELIBERI_TRUSTED_SERVICE_DIDS: %w", err)
		}
		cfg.TrustedServiceDIDs[i] = did.String()
	}
	if cfg.MirrorDid != "" {
		if _, err := syntax.ParseDID(cfg.MirrorDid); err != nil {
			return nil, fmt.Errorf("DELIBERI_MIRROR_DID: %w", err)
		}
	}
	if _, err := syntax.ParseDID(cfg.PocketServiceDid); err != nil {
		return nil, fmt.Errorf("DELIBERI_POCKET_SERVICE_DID: %w", err)
	}
	for name, value := range map[string]string{"DELIBERI_MIRROR_URL": cfg.MirrorUrl, "DELIBERI_POCKET_URL": cfg.PocketUrl} {
		if err := checkHTTPUrl(name, value); err != nil {
			return nil, err
		}
	}
	if cfg.NotifyEndpoint == "" {
		cfg.NotifyEndpoint = "https://" + cfg.Hostname
	}
	u, err := url.Parse(cfg.NotifyEndpoint)
	if err != nil || u.Scheme != "https" || u.Hostname() == "" ||
		u.User != nil || u.RawQuery != "" || u.ForceQuery || u.Fragment != "" {
		return nil, fmt.Errorf("DELIBERI_NOTIFY_ENDPOINT: expected an https base url")
	}
	return &cfg, nil
}

func checkHTTPUrl(name, raw string) error {
	if raw == "" {
		return nil
	}
	u, err := url.Parse(raw)
	if err != nil || (u.Scheme != "http" && u.Scheme != "https") || u.Host == "" {
		return fmt.Errorf("%s: %q isn't an http or https url", name, raw)
	}
	return nil
}
