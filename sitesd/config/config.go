package config

type Config struct {
	Core       Core
	Cloudflare Cloudflare
}

type Core struct {
	Dev bool
}

type Cloudflare struct {
	AccountId string
	KV        KVConfig
	R2        R2Config
}

type KVConfig struct {
	NamespaceId string
	ApiToken    string
}

type R2Config struct {
	BridgeURL       string
	BridgeToken     string
	AccessKeyID     string
	SecretAccessKey string
	Bucket          string
}
