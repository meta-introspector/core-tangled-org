#!/usr/bin/env bash
# usage: unmark_knot.sh <legacy knot host> [db]
# unmarks, in the liar hydrant, every repo DID whose sh.tangled.repo lived on <legacy knot host>.
# needs: ssh -L 13011:127.0.0.1:13010 hyd-gcp-prod-eu-1
set -euo pipefail
cd "$(dirname "$0")/../../.."

KNOT=${1:?usage: $0 <legacy knot host> [db]}
DB=${2:-tmp/sh_org/hyd-b-final.db}
HYDRANT=${HYDRANT_ADMIN_URL:-http://127.0.0.1:13011}
BATCH=${BATCH:-500}
out=$(mktemp)
trap 'rm -f "$out"' EXIT

total=0
while read -r batch; do
	jq -cn --argjson dids "$batch" '{dids: $dids}' |
		curl -sS --fail-with-body -H 'content-type: application/json' --data-binary @- \
			"$HYDRANT/xrpc/org.tangled.foster.adminUnmarkLiarAccount" >"$out" ||
		{ cat "$out" >&2; echo; echo "failed batch starting at $(jq -r '.[0]' <<<"$batch")" >&2; exit 1; }
	total=$((total + $(jq .unmarked "$out")))
	echo "unmarked: $total"
done < <(sqlite3 -init /dev/null -batch -noheader -list "file:$DB?mode=ro" "
	SELECT DISTINCT substr(m.org_uri, 6, instr(substr(m.org_uri, 6), '/') - 1)
	FROM records r JOIN migrated m ON m.sh_uri = r.sh_uri
	WHERE r.sh_nsid = 'sh.tangled.repo'
	  AND json_extract(r.sh_record, '$.knot') = '$KNOT'
	  AND m.org_uri LIKE '%/org.tangled.repo.manifest/%'
	ORDER BY 1" |
	jq -Rc --argjson n "$BATCH" '[., inputs] | _nwise($n)')
