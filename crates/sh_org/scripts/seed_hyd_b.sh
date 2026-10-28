#!/usr/bin/env bash
# seeds liar services pds2.mock.tangled.org + knot2.mock.tangled.org and marks the accounts in hyd-gcp-prod-eu-1.
# needs: ssh -L 13011:127.0.0.1:13010 hyd-gcp-prod-eu-1
cd "$(dirname "$0")/../.."

export SH_ORG_WORKERS=32
export SH_ORG_SEED_WORKERS=4
export SH_ORG_KNOT_WORKERS=16
export RUST_LOG=sh_org=debug
export HYDRANT_URL=ws://hyd-eu-1

export SH_ORG_DB=tmp/sh_org/hyd-b-final.db

export BSKY_AVATARS=tmp/sh_org/bsky-avatars.csv
# export APPVIEW_DB=tmp/sh_org/appview-1028.db
# export MERGE_BASES=tmp/sh_org/merge-base-1028.csv
export APPVIEW_DB=tmp/sh_org/appview-1029-final.db
export MERGE_BASES=tmp/sh_org/merge-base-1029-final.csv

export SH_ORG_PDS_URL=https://pds2.mock.tangled.org
export SH_ORG_PDS_ADMIN_TOKEN=

export SH_ORG_KNOT_URL=https://knot2.mock.tangled.org
export SH_ORG_KNOT_ADMIN_TOKEN= # KNOT_SERVER_ADMIN_SECRET

export SH_ORG_HYDRANT_ADMIN_URL=http://127.0.0.1:13011

nix develop -c cargo run --release -p sh_org -- "$@"
