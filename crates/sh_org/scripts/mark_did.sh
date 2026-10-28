#!/usr/bin/env bash
# usage: mark_did.sh <did> <pds>
# needs: ssh -L 13010:127.0.0.1:13010 hyd-next-dev-eu-1
set -euo pipefail
HYDRANT=${HYDRANT_ADMIN_URL:-http://127.0.0.1:13010}
jq -cn --arg did "$1" --arg pds "$2" '{dids: [$did], pds: $pds}' |
	curl -sS --fail-with-body -H 'content-type: application/json' --data-binary @- \
		"$HYDRANT/xrpc/org.tangled.foster.markLiarAccount"
echo
