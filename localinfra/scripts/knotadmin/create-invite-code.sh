#!/usr/bin/env bash
set -o errexit
set -o nounset
set -o pipefail

KNOT_HOSTNAME=knot2.tngl.boltless.dev
KNOT_LEGACY_ADMIN_SECRET=super-strong-devonly-key

curl \
  --fail \
  --silent \
  --show-error \
  --request POST \
  --user "admin:${KNOT_LEGACY_ADMIN_SECRET}" \
  --header "Content-Type: application/json" \
  --data '{"useCount": 1}' \
  "https://${KNOT_HOSTNAME}/xrpc/org.tangled.temp.server.createInviteCode" | jq --raw-output '.code'
