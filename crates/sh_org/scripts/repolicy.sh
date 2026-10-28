#!/usr/bin/env bash
# usage: repolicy.sh <repo did> [knot url]
# makes the knot's registry pick up the manifest's contributionPolicy: puts the manifest with
# `members`, then with the original policy. needs `goat account login` as the repo owner or a knot admin.
set -euo pipefail

R=${1:?usage: $0 <repo did> [knot url]}
K=${2:-https://knot1.tangled.sh}/xrpc

current=$(curl -sS --fail-with-body "$K/com.atproto.repo.getRecord?repo=$R&collection=org.tangled.repo.manifest&rkey=self" | jq .value)
policy=$(jq -r '.contributionPolicy // "anyone"' <<<"$current")
detour=$([[ $policy == members ]] && echo anyone || echo members)

put() {
	local tok
	tok=$(goat account service-auth --aud "$R" --lxm com.atproto.repo.putRecord --duration-sec 120)
	jq -n --arg r "$R" --arg p "$1" --argjson rec "$current" \
		'{repo: $r, collection: "org.tangled.repo.manifest", rkey: "self", record: ($rec | .contributionPolicy = $p)}' |
		curl -sS --fail-with-body -H "Authorization: Bearer $tok" -H 'content-type: application/json' \
			--data-binary @- "$K/com.atproto.repo.putRecord"
	echo
}

echo "$R: $policy -> $detour -> $policy"
put "$detour"
put "$policy"
