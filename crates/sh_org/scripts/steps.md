# sh.tangled → org.tangled: full migration run

## 0. Clear

Hydrant:
```sh
sudo systemctl stop hydrant
sudo rm -rf /var/lib/hydrant/db
sudo systemctl start hydrant
```

Tranquil-PDS:
```sh
sudo systemctl stop tranquil-pds
sudo -u postgres dropdb tranquil-pds && sudo -u postgres createdb -O tranquil-pds tranquil-pds && sudo find /var/lib/tranquil-pds/blobs /var/lib/tranquil-pds/store -mindepth 1 -delete
sudo systemctl start tranquil-pds
```

Knot:
```sh
sudo systemctl stop knot-rs
sudo mv /var/lib/knot/repos /var/lib/knot/repos.back && sudo mv /var/lib/knot/lfs /var/lib/knot/lfs.back && sudo systemd-tmpfiles --create
sudo systemctl start knot-rs
sudo rm -rf /var/lib/knot/repos.back /var/lib/knot/lfs.back
```

## 1. Prepare

- Fresh liar PDS: tranquil-pds, ref `liar`, at `https://pds.mock.tangled.org`. Needs an admin token.
- Fresh foster knot: knot2 in foster mode, at `https://knot1.mock.tangled.org`. Needs an admin token.
- Fresh destination hydrant: `~/repo/hydrant`, ref `liar`, on VM `hyd-next-dev-eu-1`. It must have an empty `liar_accounts`.
- Run appview's entity-state backfill (`backfill-entity-state`) first, so closed or merged issues and pulls with no state record get one on the PDSes. sh_org reads state records and label ops only from hydrant now.
- Snapshot the appview DB on the prod host. Don't rsync the live file: it gives a corrupt copy.
  ```sh
  sqlite3 /path/to/appview.db "VACUUM INTO '/tmp/appview-MMDD.db'"
  rsync -avz -e "ssh -p 2222" --rsync-path="sudo rsync" tangler@appview-arn:/tmp/appview-MMDD.db tmp/sh_org/appview-MMDD.db
  sqlite3 "file:tmp/sh_org/appview-MMDD.db?immutable=1" "pragma quick_check"   # expect: ok
  ```
- Point the run script (`tmp/sh_org/public.sh`) at the new inputs:
  - `APPVIEW_DB=tmp/sh_org/appview-MMDD.db`
  - `SH_ORG_DB=` a new, nonexistent file. sh_org starts from scratch.
  - `SH_ORG_PDS_ADMIN_TOKEN`, `SH_ORG_KNOT_ADMIN_TOKEN`: the tokens of the fresh liar PDS and foster knot.
  - `BSKY_AVATARS=tmp/sh_org/bsky-avatars.csv`. Optional; regenerate it with `tmp/sh_org/bsky_avatars.py`.
  - `MERGE_BASES=tmp/sh_org/merge-base.csv`, for `org.tangled.review.patch`. Regenerate it from the same appview snapshot (see below).

### Regenerate merge-base.csv

```sh
tmp/sh_org/merge-base.py tmp/sh_org/appview-MMDD.db [out.csv]
```

- **Output:** `out.csv`, default `tmp/sh_org/merge-base.csv`. One row per pull, columns `sh_uri,tip_commit,target_branch,merge_base,error`.
  - A failed pull has an empty `merge_base`, and `error` is one of `no-tip`, `tip-unfetchable`, `no-target-head` or `no-merge-base`. Failures are final.
  - sh_org refuses a file without the `error` column.
  - The file is replaced only when the run finishes.
- **Incremental:** if `out.csv` already exists, rows whose tip hasn't changed are kept, and only new or resubmitted pulls are computed. See `# Deploy Flow`.
- **Bobbin:** it computes merge-bases against bobbin's current branch heads, so bobbin has to be serving the target repos' branches.
- **Different bobbin:** set `BOBBIN_URL=...` to use another one.
- **Run time:** a full run over every pull took about 20 minutes for appview-1022 (15,546 pulls). On stderr it prints how many pulls it is computing and a count per result.

## 2. Run

```sh
ssh -L 13011:127.0.0.1:13010 hyd-next-dev-eu-1   # hydrant admin api, keep open
tmp/sh_org/seed_hyd_b.sh
```

The run goes through four stages:
- Phase 1 ingests from the source hydrant (`ws://hyd-eu-1`). Once the stream goes quiet, it loads records from appview.
- Phase 2 migrates the records.
- Phase 3 seeds users to the liar PDS and repos to the foster knot.
- Each account is marked in hydrant once it's done, but only if `SH_ORG_HYDRANT_ADMIN_URL=http://127.0.0.1:13011` is set. `seed_hyd_b.sh` doesn't set it today. Without it, run `tmp/sh_org/mark.sh all` after seeding, and `tmp/sh_org/mark_did.sh <did> <pds>` for single accounts.

sh_org never exits, because phase 1 keeps tailing. It's done when:
- `accounts` has no `pending`/`seeding` rows left: `mark.sh` prints whatever isn't `done`.
- Hydrant's `/stats` shows its backfill drained. That takes a while; the last run went at about 580 repos/min.

## change hydrant liar services and re-mark

- redeploy hydrant
- stop, wipe, restart
- run mark.sh all

## 3. Point the services at the destination hydrant

- bobbin: `BOBBIN_HYDRANT_URL` and `BOBBIN_SLINGSHOT_URL`.
- knotmirror (`mirror-eun1`): its hydrant `/stream`.
- web (svfe-next-dev): the liar PDS URL, and bobbin for `org.tangled.foster.unmarkLiarAccount`.

reset knotmirror hydrant cursor:
```sh
sudo systemctl stop knotmirror
sudo -u postgres psql gitmirror -c "delete from hydrant_cursor where id = 0;"
sudo systemctl start knotmirror
```

WAIT FOR HYDRANT TO CATCH UP!!

redeploy bobbin
```sh
nix run .#deploy -- images --target next-dev --ref next-dev --build-on lucie
```

## Open / not covered yet

- Repo DIDs without a manifest (207 last run) are skipped by the knot seeder.
- `failed-accounts.csv`: accounts whose seeding failed, e.g. artifact blobs on dead PDSes.
- `review.patch.ticket` is a TID in knot2, but migrated tickets use number rkeys.
- Pulls whose tip is gone, and older submissions, get no patch.
- How the fresh liar PDS, knot and hydrant get deployed and reset isn't written down here.

# Deploy Flow

The liar PDS and foster knot can't be wiped between the appview snapshot and the DNS cutover. Instead, keep one `SH_ORG_DB` for the whole window and refresh it: take a new snapshot, generate a new merge-base file, restart. Tested on `appview-1022` → `appview-1025` (`tmp/sh_org/1026-5*`).

## 1. First run

```sh
tmp/sh_org/merge-base.py tmp/sh_org/appview-A.db tmp/sh_org/merge-base-A.csv
SH_ORG_DB=tmp/sh_org/deploy.db APPVIEW_DB=tmp/sh_org/appview-A.db MERGE_BASES=tmp/sh_org/merge-base-A.csv tmp/sh_org/public.sh
```

- Every pull gets a row in `merge-base-A.csv`, including the ones that fail (`error` column). Failures are final: they aren't retried later.
- A pull without a merge-base is migrated without an `org.tangled.review.patch`.
- Phase 1 reads the live hydrant, so records written after the snapshot are ingested too. Ones that need an appview lookup (repo DID, owner, collaborator) stay blocked until a newer snapshot knows them.

## 2. Refresh, as many times as needed until the cutover

Take a new snapshot (run `backfill-entity-state` first). While sh_org keeps running, generate the next merge-base file, starting from a copy of the previous one:

```sh
cp tmp/sh_org/merge-base-A.csv tmp/sh_org/merge-base-B.csv
tmp/sh_org/merge-base.py tmp/sh_org/appview-B.db tmp/sh_org/merge-base-B.csv
```

It only recomputes pulls that are new or whose tip changed (406 of 15,905 for 1022 → 1025, versus about 20 minutes for the first full run).

Then stop sh_org and restart it on the **same** DB:

```sh
pkill -f target/release/sh_org
SH_ORG_DB=tmp/sh_org/deploy.db APPVIEW_DB=tmp/sh_org/appview-B.db MERGE_BASES=tmp/sh_org/merge-base-B.csv tmp/sh_org/public.sh
```

On startup, sh_org:
- Re-queues blocked rows.
- Re-checks records that appview didn't allow last time (`ignored`, `unauthorized:` notes).
- Re-queues migrated pulls that have a merge-base in the new file but no patch for that tip. They keep their ticket number; the patch is appended as a new record with the CID as its rkey. A pull resubmitted with a new tip ends up with one patch per tip. Logged as `pulls get their patch this run patchless=N`.
- Loads the appview-only records from the new snapshot once the stream goes quiet.

Seeding (phase 3) carries the new and updated records to the liar PDS and foster knot.

## 3. Check

The run has settled when its `scheduler ready=0 … in_flight=0 retrying=0` line stays the same for about 2 minutes. To see what changed, take a per-record snapshot (`sh_uri,sh_nsid,state,note,patches`) before and after the restart and diff them; see `tmp/sh_org/1026-5-before.csv`, `1026-5-after.csv` and `1026-5-transitions.csv`.

1022 → 1025 result:
- 222 pulls got their first patch, and 42 resubmitted pulls got a second one on the same ticket.
- Blocked rows went from 968 to 819.
- 417 repos are still blocked: old repos with a repo DID that no appview snapshot knows. A newer snapshot won't fix them.
