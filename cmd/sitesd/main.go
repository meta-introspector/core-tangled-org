package main

import (
	"context"
	"fmt"
	"log/slog"
	"os"
	"os/signal"
	"syscall"

	"tangled.org/core/log"
	"tangled.org/core/sitesd"
)

func envOr(key, fallback string) string {
	if v := os.Getenv(key); v != "" {
		return v
	}
	return fallback
}

func envBool(key string) bool {
	v := os.Getenv(key)
	return v == "1" || v == "true"
}

func main() {
	ctx, stop := signal.NotifyContext(context.Background(), syscall.SIGINT, syscall.SIGTERM)
	defer stop()

	logger := log.New("sitesd")
	ctx = log.IntoContext(ctx, logger)

	opts := sitesd.Options{
		Listen:         envOr("SITESD_LISTEN", ":8080"),
		InternalListen: envOr("SITESD_INTERNAL_ADDR", ""),
		WorkerURL:      envOr("SITESD_WORKER_URL", "https://sites.tangled.org"),
		Audience:       envOr("SITESD_AUDIENCE", "did:web:sites.tangled.org"),
		Issuer:         envOr("SITESD_ISSUER", "did:web:sitesd.tangled.network"),
		KeyHex:         envOr("SITESD_PRIVATE_KEY", ""),
		Knots:          os.Getenv("SITESD_KNOTS"),
		Jetstream:      os.Getenv("SITESD_JETSTREAM_ENDPOINT"),
		RedisAddr:      os.Getenv("SITESD_REDIS"),
		Dev:            envBool("SITESD_DEV"),
	}

	if err := sitesd.Serve(ctx, logger, opts); err != nil {
		slog.Error("sitesd failed", "err", err)
		fmt.Fprintf(os.Stderr, "sitesd failed: %v\n", err)
		os.Exit(1)
	}
}
