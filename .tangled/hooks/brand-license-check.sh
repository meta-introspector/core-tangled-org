#!/usr/bin/env bash
#
# brand-license-check.sh — keep the brand carve-out in `license` honest.
#
# The indented paths under "Exceptions" in the root `license` are the source of
# truth for what is licensed under `license-brand` instead of MIT. This fails if:
#
#   - a listed path no longer exists (moved or deleted without updating `license`)
#   - a source file under a listed path lacks the SPDX header near its top
#   - a file outside the listed paths carries the SPDX header (missing listing)
#   - the Dolly mark's path data appears outside the listed paths
#
# Markdown, images, svg and data files can't or shouldn't carry a header; the
# listing in `license` covers them.
#
# Usage: brand-license-check.sh
# Exit status: 0 = clean, 1 = at least one problem.

set -euo pipefail
export GIT_LITERAL_PATHSPECS=1
cd "$(git rev-parse --show-toplevel)"

ID="LicenseRef-Tangled-Brand"
HEADER="SPDX-License-Identifier: $ID"
HEADER_LINES=12
SOURCE_RE='\.(ts|tsx|js|mjs|cjs|go|svelte|astro|css|html|sh)$'
SELF=".tangled/hooks/brand-license-check.sh"

# a coordinate run from each drawing of the mark (32px logo, animated fur,
# ogre card, jobs page, 16px icon)
FINGERPRINTS=(
	"M15.0788 2.28032"
	"M21.0971 30.866"
	"M15.6035 22.5373"
	"m 16.775491,24.987061"
	"M7.53957 1.39097"
)

paths=()
while IFS= read -r p; do
	paths+=("$p")
done < <(awk '/^Exceptions$/ { on = 1; next } on && /^  [^ ]/ { print $1 }' license)

if [ ${#paths[@]} -eq 0 ]; then
	echo "brand-license: no paths listed under Exceptions in license" >&2
	exit 1
fi

listed() {
	local f="$1" p
	for p in "${paths[@]}"; do
		case "$p" in
		*/) [[ "$f" == "$p"* ]] && return 0 ;;
		*) [[ "$f" == "$p" ]] && return 0 ;;
		esac
	done
	return 1
}

fail=0
problem() {
	echo "brand-license: $*" >&2
	fail=1
}

files() {
	git ls-files --cached --others --exclude-standard -- "$@"
}

has_header() {
	awk -v h="$HEADER" -v n="$HEADER_LINES" 'NR > n { exit } index($0, h) { found = 1; exit } END { exit !found }' "$1"
}

for p in "${paths[@]}"; do
	if [ -z "$(files "$p")" ]; then
		problem "$p is listed in license but does not exist"
		continue
	fi
	while IFS= read -r f; do
		[[ "$f" =~ $SOURCE_RE ]] && [ -f "$f" ] || continue
		has_header "$f" || problem "$f is missing '$HEADER'"
	done < <(files "$p")
done

while IFS= read -r f; do
	case "$f" in "$SELF" | license | license-brand) continue ;; esac
	has_header "$f" || continue
	listed "$f" || problem "$f carries '$HEADER' but is not listed under Exceptions in license"
done < <(git grep --untracked -lF "$HEADER" || true)

fp_args=()
for fp in "${FINGERPRINTS[@]}"; do
	fp_args+=(-e "$fp")
done
while IFS= read -r f; do
	case "$f" in "$SELF" | license | license-brand) continue ;; esac
	listed "$f" || problem "$f contains the Dolly mark but is not listed under Exceptions in license"
done < <(git grep --untracked -lF "${fp_args[@]}" || true)

if [ "$fail" -eq 0 ]; then
	echo "brand-license: ${#paths[@]} listed paths ok"
fi
exit "$fail"
