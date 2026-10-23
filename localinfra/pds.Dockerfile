# Development only. Not for production use.
ARG PDS_IMAGE=ghcr.io/bluesky-social/pds:0.4.5036
FROM ${PDS_IMAGE}

ADD --checksum=sha256:510685dfce6010b74a1a250af7de1204e1b9901be152a39f5dd6be85fc6d6084 \
    https://media.timeless.co/type/Timeless-Type-Family-1.094.zip /tmp/pds-theme/timeless.zip
COPY pds-patch.mjs pds-theme.css /tmp/pds-theme/
RUN set -eu; \
    cd /tmp/pds-theme; \
    unzip -q -j timeless.zip Timeless-Type-Family-1.094/Sans-Grotesk/TimelessSansVF.woff2; \
    node pds-patch.mjs /app pds-theme.css TimelessSansVF.woff2; \
    cd /; \
    rm -r /tmp/pds-theme
