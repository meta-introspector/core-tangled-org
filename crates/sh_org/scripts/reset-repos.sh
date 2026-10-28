#!/usr/bin/env bash
# usage: reset-repos.sh [db]
# after wiping the foster knot: every repo account and its rows go back to unseeded
set -euo pipefail
cd "$(dirname "$0")/../.."
DB=${1:-tmp/sh_org/1025.db}
lsof -t "$DB" >/dev/null 2>&1 && { echo "something still has $DB open: $(lsof -t "$DB" | tr '\n' ' ')" >&2; exit 1; }
sqlite3 -init /dev/null "$DB" <<'SQL'
BEGIN IMMEDIATE;
UPDATE migrated SET seeded = 0
 WHERE seeded = 1
   AND substr(org_uri, 6, instr(substr(org_uri, 6), '/') - 1) IN (SELECT did FROM accounts WHERE kind = 'repo');
SELECT 'migrated reset', changes();
UPDATE blobs SET seeded = 0 WHERE seeded = 1 AND did IN (SELECT did FROM accounts WHERE kind = 'repo');
SELECT 'blobs reset', changes();
UPDATE accounts SET state = 'pending', retry_count = 0, retry_after = 0, note = NULL WHERE kind = 'repo';
SELECT 'accounts reset', changes();
COMMIT;
SQL
