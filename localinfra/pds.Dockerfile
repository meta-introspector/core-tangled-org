# Development only. Not for production use.
ARG PDS_IMAGE=ghcr.io/bluesky-social/pds:0.4.5034
FROM ${PDS_IMAGE}

# the oauth provider caches client metadata (and jwks) in memory for 10min with no
# config knob, so scope edits in web/ wouldn't apply until it expires
RUN set -eu; \
    f=$(find /app/node_modules/.pnpm -path '*@atproto/oauth-provider/dist/oauth-provider.js' | head -1); \
    [ -n "$f" ] || { echo "oauth-provider.js not found; pds layout changed" >&2; exit 1; }; \
    grep -q "ttl: 600e3" "$f" || { echo "client cache ttl not in the expected shape; re-check the patch" >&2; exit 1; }; \
    sed -i "s/ttl: 600e3/ttl: 1e3/g" "$f"; \
    ! grep -q "ttl: 600e3" "$f"

COPY pds-theme.mjs /tmp/pds-theme.mjs
RUN set -eu; \
    m=$(find /app/node_modules/.pnpm \
          -path '*@atproto/oauth-provider-ui/dist/bundle-manifest.json' \
        | head -1); \
    [ -n "$m" ] || { echo "oauth-provider-ui manifest not found; pds layout changed" >&2; exit 1; }; \
    node /tmp/pds-theme.mjs "$m"; \
    rm /tmp/pds-theme.mjs
