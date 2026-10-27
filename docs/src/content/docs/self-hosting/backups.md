---
title: Backups and recovery
description:
  What each self-hosted Tangled service stores, what to back up, and
  what happens when you lose it.
---

Each Tangled service keeps a small amount of state on disk. This page
lists what to back up for each one and what losing it costs. Your
account and profile records live on your PDS and are backed up there,
not by any service on this page.

The short version for a knot:

```sh
# stop, copy, start: a consistent copy of the whole knot
systemctl stop knot-rs
tar -C /var/lib/knot -czf knot-$(date +%F).tar.gz repos sealed-keys ssh_host_key   # add lfs/ if enabled
systemctl start knot-rs
```

Store the master key (`KNOT_MASTER_KEY`) separately from that archive.

## Knot

Knot 2 has no database. Git is its store, so the repository directory
holds every repository, the repo accounts' records (issues, pulls,
comments, the manifest), and the knot's membership and collaborator
data.

| Item            | Config key                                | If lost                                                                                              |
| --------------- | ----------------------------------------- | ---------------------------------------------------------------------------------------------------- |
| Master key      | env var named by `secrets.master_key_env` | Sealed key file is unreadable; same as losing it                                                     |
| Sealed key file | `secrets.sealed_key_file`                 | The knot can't sign for its repo DIDs and loses control of their identities. Git data stays readable |
| Repositories    | `repo.scan_path`                          | Everything the knot hosts                                                                            |
| LFS store       | `lfs.store_path`                          | LFS objects; pointers in git remain                                                                  |
| SSH host key    | `server.ssh_host_key_file`                | Regenerated on start; users see a host key change warning                                            |
| ACME cache      | `tls.acme_cache_dir`                      | Certificates are reissued, within ACME rate limits                                                   |

Back up the master key and the sealed file as a pair, and keep at least
one copy of the master key off the knot. Copying `repos/` while the knot
accepts pushes can catch a ref update halfway; stop the knot or use a
filesystem snapshot (ZFS, Btrfs, LVM) for a consistent copy.

To restore, put the files back at the same paths, set the same master
key, and start the knot with the same hostname. The knot's identity is
`did:web:<hostname>`, so restoring onto a new hostname breaks every repo
DID's service endpoint.

## Spindle

| Item               | Default location                                       | If lost                                                                                                             |
| ------------------ | ------------------------------------------------------ | ------------------------------------------------------------------------------------------------------------------- |
| `spindle.db`       | `SPINDLE_SERVER_DB_PATH` (`/var/lib/spindle` on NixOS) | Run history, secrets (with the `sqlite` provider), webhooks, quotas, bans, cache metadata, and registered executors |
| `hydrant/`         | `SPINDLE_SERVER_HYDRANT_DIR`                           | Hydrant's backfill database and cursor; spindle backfills every owner again on the next start                       |
| `repos/`           | `SPINDLE_SERVER_REPO_DIR`                              | Sparse clones, refetched on demand                                                                                  |
| Logs and artifacts | artifact store (disk dir or S3)                        | Old logs                                                                                                            |
| Identity key       | `SPINDLE_SERVER_KEY_PATH`                              | A new key changes the spindle's `#atproto` key; services that cached the old one reject it until they refetch |
| OIDC key           | `SPINDLE_OIDC_KEY_PATH`                                | A new key gets a new key ID; trust policies that pinned the old one need updating                                   |
| CI cache           | `SPINDLE_CACHE_*`                                      | Workflows run uncached until it refills                                                                             |

With the `sqlite` provider, `spindle.db` contains secrets in plain text:
encrypt its backups. With OpenBao, back up OpenBao according to its own
documentation, along with the AppRole credentials the proxy uses. Copy
SQLite files with `sqlite3 spindle.db ".backup spindle.bak"` rather than
`cp` while spindle runs.

## Index and frontend

| Service    | State                                | If lost                                                                                           |
| ---------- | -----------------------------------  | ------------------------------------------------------------------------------------------------- |
| Hydrant    | `HYDRANT_DATABASE_PATH`              | Refetched from PDSes and knots by backfill, slowly. Accounts whose source is offline stay missing |
| Bobbin     | none                                 | Rebuilt from hydrant on every start                                                               |
| Knotmirror | Postgres plus `KNOTMIRROR_SCAN_PATH` | Refetched from knots                                                                              |
| Web        | none                                 |                                                                                                   |
| Deliberi   | `DELIBERI_DB_PATH`                   | Verified emails, notification preferences, and signup state. Not recoverable from the network     |

Of these, only deliberi holds data that exists nowhere else. Hydrant is
worth backing up anyway on a large network, since a full backfill takes
long and depends on every source still being online.

[Run a knot](/docs/self-hosting/knot/) explains the master key, and
[Upgrading to Knot 2](/docs/upgrading/knot-2/) the snapshot to take
before a migration.
