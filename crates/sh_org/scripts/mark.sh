#!/usr/bin/env bash
# usage: mark.sh [user|repo|all]
# marks every `done` account in hydrant: users on the liar pds, repos on the liar knot.
# needs: ssh -L 13010:127.0.0.1:13010 hyd-next-dev-eu-1
set -euo pipefail
cd "$(dirname "$0")/../.."

DB=${SH_ORG_DB:-tmp/sh_org/1025.db}
HYDRANT=${HYDRANT_ADMIN_URL:-http://127.0.0.1:13010}
BATCH=${BATCH:-500}
KIND=${1:-all}
out=$(mktemp)
trap 'rm -f "$out"' EXIT

mark() {
	local kind=$1 pds=$2 total=0
	while read -r batch; do
		jq -cn --argjson dids "$batch" --arg pds "$pds" '{dids: $dids, pds: $pds}' |
			curl -sS --fail-with-body -H 'content-type: application/json' --data-binary @- \
				"$HYDRANT/xrpc/org.tangled.foster.markLiarAccount" >"$out" ||
			{ cat "$out" >&2; echo; echo "failed batch starting at $(jq -r '.[0]' <<<"$batch")" >&2; exit 1; }
		total=$((total + $(jq length <<<"$batch")))
		echo "$kind: $total"
	done < <(sqlite3 -init /dev/null -batch -noheader -list "$DB" "SELECT did FROM accounts WHERE kind = '$kind' AND state = 'done' ORDER BY did" |
		jq -Rc --argjson n "$BATCH" '[., inputs] | _nwise($n)')
}

[[ $KIND == user || $KIND == all ]] && mark user https://pds.mock.tangled.org
[[ $KIND == repo || $KIND == all ]] && mark repo https://knot1.mock.tangled.org
sqlite3 -init /dev/null -csv -header "$DB" "SELECT kind, state, count(*) AS accounts FROM accounts WHERE state != 'done' GROUP BY 1, 2"
