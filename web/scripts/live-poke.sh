#!/usr/bin/env bash
# writes issues, pulls, pushes, resubmits, comments and reactions to a localinfra repo the
# way web does, to watch live updates on another tab
set -euo pipefail

usage() {
	cat >&2 <<'EOF'
usage: live-poke.sh [-u user] [-p password] <owner>/<repo> <command> [args]

commands:
  issue [title]                     open an issue, prints its rkey
  push <branch> [from-branch]       commit a change to a branch, creating it from from-branch
                                    (default branch) when it doesn't exist yet
  pr <head-branch> [base-branch]    open a pull from a branch of the same repo
  resubmit <rkey> [--no-push]       push a commit to the pull's source branch, then submit it
                                    as a new version. --no-push submits the branch as it is
  comment <rkey> [text]             comment on an issue or pull
  react <rkey|at-uri> [emoji]       react to an issue, pull or comment (default 👍)
  unreact <reaction-at-uri>         take a reaction back
  close <rkey> | reopen <rkey>      change an issue's state
  burst                             issue, comment and reaction a second apart

env: PDS_URL (https://pds.tngl.boltless.dev), BOBBIN_URL (https://bobbin.tngl.boltless.dev),
     CA_CERT (localinfra/certs/root.crt), KNOT_SSH (127.0.0.1:2223),
     KEY_DIR (~/.cache/live-poke), where push keeps an ssh key per user and registers it once
user defaults to alice, a handle without dots becomes <user>.pds.tngl.boltless.dev
EOF
	exit 2
}

here=$(cd "$(dirname "$0")" && pwd)
PDS_URL=${PDS_URL:-https://pds.tngl.boltless.dev}
BOBBIN_URL=${BOBBIN_URL:-https://bobbin.tngl.boltless.dev}
CA_CERT=${CA_CERT:-$here/../../localinfra/certs/root.crt}
KNOT_SSH=${KNOT_SSH:-127.0.0.1:2223}
KEY_DIR=${KEY_DIR:-$HOME/.cache/live-poke}
user=alice
password=password

while getopts "u:p:h" opt; do
	case $opt in
		u) user=$OPTARG ;;
		p) password=$OPTARG ;;
		*) usage ;;
	esac
done
shift $((OPTIND - 1))
[ $# -ge 2 ] || usage
[[ $user == *.* ]] || user="$user.pds.tngl.boltless.dev"

fullname=$1
command=$2
shift 2

curl_() {
	curl -sS --fail-with-body --cacert "$CA_CERT" "$@"
}

now() {
	date -u +%Y-%m-%dT%H:%M:%S.000Z
}

session=$(curl_ -X POST "$PDS_URL/xrpc/com.atproto.server.createSession" \
	-H 'content-type: application/json' \
	-d "$(jq -n --arg id "$user" --arg pw "$password" '{identifier: $id, password: $pw}')")
access=$(jq -r .accessJwt <<<"$session")
me=$(jq -r .did <<<"$session")

owner=${fullname%%/*}
name=${fullname#*/}
if [[ $owner != did:* ]]; then
	[[ $owner == *.* ]] || owner="$owner.pds.tngl.boltless.dev"
	owner=$(curl_ "$PDS_URL/xrpc/com.atproto.identity.resolveHandle?handle=$owner" | jq -r .did)
fi
repo_info=$(curl_ "$BOBBIN_URL/xrpc/org.tangled.repo.getRepoByName?owner=$owner&name=$name")
repo=$(jq -r '.uri | split("/")[2]' <<<"$repo_info")
knot=https://$(jq -r .knot <<<"$repo_info")

# the knot checks aud against the repo did, not its own
knot_call() {
	local nsid=$1 body=$2 token
	token=$(curl_ -G "$PDS_URL/xrpc/com.atproto.server.getServiceAuth" \
		-H "authorization: Bearer $access" \
		--data-urlencode "aud=$repo" --data-urlencode "lxm=$nsid" | jq -r .token)
	curl_ -X POST "$knot/xrpc/$nsid" \
		-H "authorization: Bearer $token" -H 'content-type: application/json' \
		-d "$(jq -c --arg repo "$repo" '. + {repo: $repo}' <<<"$body")"
}

create() {
	knot_call com.atproto.repo.createRecord \
		"$(jq -n --arg c "$1" --argjson r "$2" '{collection: $c, record: $r}')"
}

get_record() {
	local uri=$1 at repo_did collection rkey
	at=${uri#at://}
	IFS=/ read -r repo_did collection rkey <<<"$at"
	curl_ -G "$knot/xrpc/com.atproto.repo.getRecord" \
		--data-urlencode "repo=$repo_did" --data-urlencode "collection=$collection" \
		--data-urlencode "rkey=$rkey"
}

ticket_uri() {
	if [[ $1 == at://* ]]; then echo "$1"; else echo "at://$repo/org.tangled.track.ticket/$1"; fi
}

strong_ref() {
	local uri=$1
	get_record "$uri" | jq -c --arg uri "$uri" \
		'{"$type": "com.atproto.repo.strongRef", uri: $uri, cid: .cid}'
}

rkey_of() {
	jq -r '.uri | split("/") | last'
}

open_ticket() {
	local title=$1 target=${2:-}
	create org.tangled.track.ticket "$(jq -n --arg t "$title" --arg b "$target" --arg at "$(now)" '{
		"$type": "org.tangled.track.ticket",
		title: {"$type": "org.tangled.markup.markdown#inline", text: $t},
		body: {"$type": "org.tangled.markup.markdown", text: "written by live-poke at \($at)"},
		state: "open",
		createdAt: $at
	} + (if $b == "" then {} else {targetBranch: $b} end)')"
}

comment_on() {
	local subject text=$2
	subject=$(strong_ref "$(ticket_uri "$1")")
	create org.tangled.feed.comment "$(jq -n --argjson s "$subject" --arg t "$text" --arg at "$(now)" '{
		"$type": "org.tangled.feed.comment",
		subject: $s,
		body: {"$type": "org.tangled.markup.markdown", text: $t},
		createdAt: $at
	}')"
}

react_to() {
	local subject
	subject=$(strong_ref "$(ticket_uri "$1")")
	create org.tangled.feed.reaction "$(jq -n --argjson s "$subject" --arg e "$2" --arg at "$(now)" '{
		"$type": "org.tangled.feed.reaction", subject: $s, reaction: $e, createdAt: $at
	}')"
}

set_state() {
	local uri current
	uri=$(ticket_uri "$1")
	current=$(get_record "$uri")
	knot_call com.atproto.repo.putRecord "$(jq -c --arg state "$2" '{
		collection: "org.tangled.track.ticket",
		rkey: (.uri | split("/") | last),
		swapRecord: .cid,
		record: (.value | del(."x-tngl-editor") | .state = $state)
	}' <<<"$current")"
}

branch_head() {
	curl -sS --cacert "$CA_CERT" -G "$BOBBIN_URL/xrpc/org.tangled.temp.git.getRef" \
		--data-urlencode "repo=$repo" --data-urlencode "ref=refs/heads/$1" | jq -r '.oid // empty'
}

default_branch() {
	jq -r '.value.defaultBranch // "main"' <<<"$repo_info"
}

merge_base() {
	curl_ -G "$BOBBIN_URL/xrpc/org.tangled.temp.git.getMergeBase" \
		--data-urlencode "repos=$repo" --data-urlencode "base=$1" --data-urlencode "head=$2" |
		jq -r .commit
}

# the knot reads keys from the pusher's pds, so a new one is registered there once
ssh_key() {
	local key="$KEY_DIR/$user"
	if [ ! -f "$key" ]; then
		mkdir -p "$KEY_DIR"
		ssh-keygen -q -t ed25519 -N "" -C "live-poke $user" -f "$key"
	fi
	local public
	public=$(cat "$key.pub")
	if ! curl_ -G "$PDS_URL/xrpc/com.atproto.repo.listRecords" \
		--data-urlencode "repo=$me" --data-urlencode "collection=org.tangled.key.sshKey" |
		jq -e --arg k "$public" 'any(.records[]; .value.publicKey == $k)' >/dev/null; then
		curl_ -X POST "$PDS_URL/xrpc/com.atproto.repo.createRecord" \
			-H "authorization: Bearer $access" -H 'content-type: application/json' \
			-d "$(jq -n --arg repo "$me" --arg k "$public" --arg at "$(now)" '{
				repo: $repo, collection: "org.tangled.key.sshKey",
				record: {"$type": "org.tangled.key.sshKey", publicKey: $k, name: "live-poke", createdAt: $at}
			}')" >/dev/null
		echo "registered $key.pub on $user" >&2
	fi
	echo "$key"
}

# prints the pushed commit once bobbin's mirror has it
push_commit() {
	local branch=$1 from=${2:-} key dir sha
	key=$(ssh_key)
	dir=$(mktemp -d)
	export GIT_SSH_COMMAND="ssh -F /dev/null -i $key -o IdentitiesOnly=yes -o BatchMode=yes -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null -o LogLevel=ERROR"
	local remote="ssh://$user@${KNOT_SSH%%:*}:${KNOT_SSH##*:}/$repo"
	if [ -n "$(branch_head "$branch")" ]; then
		git clone -q --depth=1 --single-branch --branch "$branch" "$remote" "$dir"
	else
		git clone -q --depth=1 --single-branch --branch "${from:-$(default_branch)}" "$remote" "$dir"
		git -C "$dir" checkout -q -b "$branch"
	fi
	echo "live-poke $(now)" >>"$dir/LIVE_POKE"
	git -C "$dir" add LIVE_POKE
	git -C "$dir" -c user.name="$user" -c user.email="$user" commit -q -m "live-poke $(date +%H:%M:%S)"
	sha=$(git -C "$dir" rev-parse HEAD)
	git -C "$dir" push -q origin "$branch" 2>/dev/null
	rm -rf "$dir"
	for _ in $(seq 1 40); do
		[ "$(branch_head "$branch")" = "$sha" ] && break
		sleep 0.5
	done
	[ "$(branch_head "$branch")" = "$sha" ] || echo "bobbin hasn't seen $sha on $branch yet" >&2
	echo "pushed ${sha:0:12} to $branch" >&2
	echo "$sha"
}

submit_patch() {
	local rkey=$1 branch=$2 target=$3 head base
	head=$(branch_head "$branch")
	[ -n "$head" ] || { echo "no branch $branch" >&2; exit 1; }
	base=$(merge_base "$(branch_head "$target")" "$head")
	knot_call org.tangled.review.submitPatch "$(jq -n \
		--arg ticket "$rkey" --arg repo "$repo" --arg branch "$branch" \
		--arg base "$base" --arg head "$head" '{
			patch: {ticket: $ticket, base: {oid: $base}, head: {oid: $head},
				sourceRepo: $repo, sourceBranch: $branch}
		}')"
}

case $command in
	issue)
		open_ticket "${1:-live-poke issue $(date +%H:%M:%S)}" | tee /dev/stderr | rkey_of
		;;
	push)
		[ $# -ge 1 ] || usage
		push_commit "$1" "${2:-}" >/dev/null
		;;
	pr)
		[ $# -ge 1 ] || usage
		head_branch=$1
		base_branch=${2:-$(default_branch)}
		ticket=$(open_ticket "live-poke pull from $head_branch" "$base_branch")
		submit_patch "$(rkey_of <<<"$ticket")" "$head_branch" "$base_branch" >&2
		rkey_of <<<"$ticket"
		;;
	resubmit)
		[ $# -ge 1 ] || usage
		uri=$(ticket_uri "$1")
		target=$(get_record "$uri" | jq -r '.value.targetBranch // empty')
		[ -n "$target" ] || { echo "$1 is not a pull" >&2; exit 1; }
		latest=$(curl_ -G "$BOBBIN_URL/xrpc/org.tangled.temp.review.listPatches" \
			--data-urlencode "ticket=$uri" --data-urlencode "order=desc" --data-urlencode "limit=1" |
			jq -c '.items[0].value')
		source_repo=$(jq -r '.source.repo // empty' <<<"$latest")
		branch=$(jq -r '.source.branch // empty' <<<"$latest")
		[ -n "$branch" ] || { echo "$1 has no source branch to resubmit from" >&2; exit 1; }
		if [ "${2:-}" != "--no-push" ]; then
			[ "$source_repo" = "$repo" ] || { echo "$1 comes from a fork, use --no-push" >&2; exit 1; }
			push_commit "$branch" >/dev/null
		fi
		submit_patch "${uri##*/}" "$branch" "$target" | jq -r .uri
		;;
	comment)
		[ $# -ge 1 ] || usage
		comment_on "$1" "${2:-live-poke comment at $(date +%H:%M:%S)}" | tee /dev/stderr | jq -r .uri
		;;
	react)
		[ $# -ge 1 ] || usage
		react_to "$1" "${2:-👍}" | jq -r .uri
		;;
	unreact)
		[ $# -ge 1 ] || usage
		knot_call com.atproto.repo.deleteRecord "$(jq -n --arg uri "$1" '{
			collection: "org.tangled.feed.reaction", rkey: ($uri | split("/") | last)
		}')" >/dev/null
		echo "deleted $1" >&2
		;;
	close) set_state "$1" closed >/dev/null && echo "closed $1" >&2 ;;
	reopen) set_state "$1" open >/dev/null && echo "reopened $1" >&2 ;;
	burst)
		rkey=$(open_ticket "live-poke burst $(date +%H:%M:%S)" | rkey_of)
		echo "issue $rkey" >&2
		sleep 1
		comment=$(comment_on "$rkey" "first!" | jq -r .uri)
		echo "comment $comment" >&2
		sleep 1
		react_to "$rkey" 🎉 >/dev/null
		react_to "$comment" 🚀 >/dev/null
		echo "reacted to both" >&2
		;;
	*) usage ;;
esac
