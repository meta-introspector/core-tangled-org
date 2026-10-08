# Development only. Not for production use.
ARG PDS_IMAGE=ghcr.io/bluesky-social/pds:0.4.5036
FROM ${PDS_IMAGE}

# the oauth provider caches client metadata (and jwks) in memory for 10min with no
# config knob, so scope edits in web/ wouldn't apply until it expires
RUN set -eu; \
    f=$(find /app/node_modules/.pnpm -path '*@atproto/oauth-provider/dist/oauth-provider.js' | head -1); \
    [ -n "$f" ] || { echo "oauth-provider.js not found; pds layout changed" >&2; exit 1; }; \
    grep -q "ttl: 600e3" "$f" || { echo "client cache ttl not in the expected shape; re-check the patch" >&2; exit 1; }; \
    sed -i "s/ttl: 600e3/ttl: 1e3/g" "$f"; \
    ! grep -q "ttl: 600e3" "$f"

ADD --checksum=sha256:510685dfce6010b74a1a250af7de1204e1b9901be152a39f5dd6be85fc6d6084 \
    https://media.timeless.co/type/Timeless-Type-Family-1.094.zip /tmp/pds-theme/timeless.zip
COPY pds-theme.mjs pds-theme.css /tmp/pds-theme/
RUN set -eu; \
    cd /tmp/pds-theme; \
    unzip -q -j timeless.zip Timeless-Type-Family-1.094/Sans-Grotesk/TimelessSansVF.woff2; \
    m=$(find /app/node_modules/.pnpm \
          -path '*@atproto/oauth-provider-ui/dist/bundle-manifest.json' \
        | head -1); \
    [ -n "$m" ] || { echo "oauth-provider-ui manifest not found; pds layout changed" >&2; exit 1; }; \
    p=$(find /app/node_modules/.pnpm \
          -path '*@atproto/oauth-provider/dist/router/assets/assets.js' \
        | head -1); \
    [ -n "$p" ] || { echo "oauth-provider assets not found; pds layout changed" >&2; exit 1; }; \
    node pds-theme.mjs "$m" "${p%/router/assets/assets.js}" pds-theme.css TimelessSansVF.woff2; \
    cd /; \
    rm -r /tmp/pds-theme
