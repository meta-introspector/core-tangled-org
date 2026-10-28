#!/usr/bin/env bash
# usage: clear_org.sh <handle-or-did>
# deletes every org.tangled.* record of the account. needs `goat account login` as that account first.
set -euo pipefail
recs=$(goat record ls "$1" | awk -F'\t' '$1 ~ /^org\.tangled\./ {print $1 "\t" $2}')
[[ -z $recs ]] && { echo "no org.tangled.* records"; exit 0; }
cut -f1 <<<"$recs" | sort | uniq -c
read -rp "delete $(wc -l <<<"$recs" | tr -d ' ') records from $1? [y/N] " ok
[[ $ok == y ]] || exit 1
while IFS=$'\t' read -r col rkey; do
	goat record delete -c "$col" -r "$rkey"
	echo "deleted $col/$rkey"
done <<<"$recs"
