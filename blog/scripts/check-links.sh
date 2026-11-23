#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2025-2026 Tangled Labs Oy
# SPDX-License-Identifier: LicenseRef-Tangled-Brand

# checks the links in a built blog: every link between pages and every
# #fragment, offline, and with --external the links out to other sites too.
#
#   scripts/check-links.sh [--external] [dir]   (dir defaults to dist)
#
# lychee can't parse the at:// uris in the standard.site <link>s (the did's
# colons read as a port) and fails on them before any exclude applies, so they
# come out of a copy of the site first.
set -euo pipefail

here=$(cd "$(dirname "$0")/.." && pwd)
external=false
if [ "${1:-}" = "--external" ]; then
	external=true
	shift
fi
site=$(readlink -f "${1:-$here/dist}")

copy=$(mktemp -d)
trap 'rm -rf "$copy"' EXIT
cp -R "$site/." "$copy"
chmod -R u+w "$copy"
find "$copy" -name '*.html' -exec sed -i.bak -E 's#<link rel="site\.standard\.[a-z]+" href="at://[^"]*">##g' {} +
find "$copy" -name '*.bak' -delete

if $external; then
	lychee --config "$here/lychee.toml" --no-progress --root-dir "$copy" "$copy/**/*.html"
else
	lychee --config "$here/lychee.toml" --offline --include-fragments --no-progress --root-dir "$copy" "$copy/**/*.html"
fi
