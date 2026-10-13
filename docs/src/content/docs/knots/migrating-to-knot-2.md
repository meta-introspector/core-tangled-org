---
title: Migrating to knot 2
description:
  "Switch an existing knot over to knot 2 with the offline knot-migrate
  tool."
---

Knot 2 is a second implementation of the knot. It serves the same
repositories under the same hostname and the same `did:web`, so every
clone URL and every `at://` reference keeps working. You move to it by
running one offline tool, `knot-migrate`, while the old knot is stopped.
Upgrading the old knot does not switch it to knot 2; the migration is
always an explicit step.

A switchover involves:

- **Rehearsals:** as many as you like, with the old knot still serving.
- **Downtime:** from the `systemctl disable` in step 1 to `listening on`
  in step 5. Most of it is copying, so it depends on how large your
  repositories are and how fast the disk is.
- **Parity:** the same knot on the same hostname, with the same owners,
  members, and collaborators.
- **A rollback path:** the old database stays untouched, and so do the
  old repositories in the default copy mode.

What changes in knot 2:

- Knot 2 has no SQLite database. Git is the only database, so members,
  collaborators, and repository owners are stored in git itself.
- Knot 2 serves SSH in-process, so you no longer need `sshd`, the
  `AuthorizedKeysCommand`, or the unix `git` account.
- Knot 2 reads SSH keys live from each user's PDS.
- Repositories created from now on stay SHA-1, matching what you already
  have. Pass `--object-format sha256` to the migration to switch new
  repositories to SHA-256.

Repository directories come across whole, hooks and commit-graphs
included. Knot 2 does not run repository hooks, and it rewrites
commit-graphs on its own maintenance schedule.

## Before you start

Install both binaries:

```sh
git clone https://tangled.org/did:plc:j5hmlfdrwkvtxm7cjmu7j2is core
cd core
nix build .#knot-rs && sudo install -m755 result/bin/knot-server /usr/local/bin/
nix build .#knot-migrate && sudo install -m755 result/bin/knot-migrate /usr/local/bin/
```

On NixOS, the `knot-rs` module writes the config file, the service unit,
and the state directory for you, so read
[Migrate on NixOS](#migrate-on-nixos) alongside this guide. Run
`./result/bin/knot-migrate` straight out of `nix build` instead of
installing it. The knot never runs the migrator, so the module leaves it
off the system entirely.

Create the directory knot 2 uses, owned by the same user the old knot
runs as, then write a master key for unsealing the per-repository
signing keys:

```sh
sudo install -d -o git -g git /var/lib/knot
sudo install -d -m 700 /etc/knot
printf 'KNOT_MASTER_KEY=%s\n' "$(openssl rand -base64 32)" | sudo tee /etc/knot/knot.env > /dev/null
sudo chmod 600 /etc/knot/knot.env
```

This writes `/etc/knot/knot.env`, readable only by root:

```sh
KNOT_MASTER_KEY=Xm9x2t2m2WNSVJ+9v0Cq0ftFhwEuLW/8x0aeCcaHiWM=
```

:::caution

Back up the master key somewhere off the server. The sealed key store is
useless without it, and the keys it seals sign every record the
migration writes.

:::

## Rehearse the migration

`knot-migrate` opens its source database read-only, so you can rehearse
as often as you like without stopping anything. Run it as root, since it
reads your `sshd` host key and the master key alongside the database:

```sh
sudo sh -c 'set -a; . /etc/knot/knot.env; set +a; exec knot-migrate \
  --source-db /home/git/knotserver.db \
  --env-file  /home/git/.knot.env \
  --host-key  /etc/ssh/ssh_host_ed25519_key \
  --plc-url   https://plc.directory \
  --target    /var/lib/knot \
  --dry-run'
```

`--env-file` supplies your hostname and repository scan path, so you
don't have to repeat them. `--dry-run` doesn't touch the target, though
SQLite still adds `knotserver.db-shm` and `knotserver.db-wal` beside a
write-ahead-log database even to read it. Rehearse until the exit code
is 0 and the last block of the report reads `scan path: writable`,
`host key algorithm: ssh-ed25519`, and
`master key: KNOT_MASTER_KEY decodes to a usable key`. Any line in that
block with an error stops the switchover.

To run the migrator in a container, mount each host directory at the
same location inside it, so every path in the command is still a host
path. Mount the target too, even though a rehearsal doesn't write there,
since it measures the free space and write permission on the target. The
`atcr.io` image runs as its own unprivileged `knot` user, so pass
`--user 0:0` to read the host key. An image built from
`knot2/Containerfile` is distroless, with its binaries in
`/usr/local/bin` instead:

```sh
sudo sh -c 'set -a; . /etc/knot/knot.env; set +a; exec docker run --rm \
  --user 0:0 -v /home/git:/home/git -v /etc/ssh:/etc/ssh:ro \
  -v /var/lib/knot:/var/lib/knot -e KNOT_MASTER_KEY \
  --entrypoint /usr/bin/knot-migrate atcr.io/tangled.org/knot:2 \
    <the same flags as above>'
```

A `:ro` mount on `/home/git` works only while the old knot is still
running. Mount it writably from step 1 onward, rehearsals included, even
though the migration only reads your database: SQLite creates an index
file beside a write-ahead-log database to read it at all. Under a `:ro`
mount, with the knot stopped and its log checkpointed, it can't, and
`knot-migrate` fails with `unable to open database file`.
`--consume-source` moves the repositories out of `/home/git`, so mount
it writably for that too.

## Read the report

```text
knot owner: did:plc:akshay
members to grant: 3
repos to adopt: 5
collaborator grants: 4

casbin cross-check drift:
acl-only collaborator grants unioned in: 1
did:plc:squid <- did:plc:boltless
table-only collaborator grants missing from acl: 1
did:plc:octopus <- did:plc:dawn
repos with no acl owner marker where the owner regains push: 1
did:plc:scallop

skipped repos: 2
did:plc:conch unrepresentable name "Test knot"
drops collaborator grant for did:plc:boltless
did:plc:tuna no git repository at the source path

transfer mode: copy
the filesystem checks used /var/lib/knot, since the scan path doesn't exist yet
scan path: writable
room to copy: 89.1GiB free is enough for the 580.0KiB that adoption will copy
host key algorithm: ssh-ed25519
master key: KNOT_MASTER_KEY decodes to a usable key

we left the target alone. Re-run without --dry-run to migrate.
```

The top block is what comes across: `repos to adopt`,
`members to grant`, and `collaborator grants`. Check them against what
you expect to have. Below that is every repository `knot-migrate` will
skip, each with its reason. The last block is the preflight on the
target, where `transfer mode: copy` and `room to copy: ... is enough`
join the three lines you rehearsed against.

**Skips.** If `repos to adopt` is lower than you expect, the skip list
shows where the rest went. A repository is skipped if its name has a
slash, a backslash, whitespace, a control character, `..`, a bare `.`,
or more than 100 bytes, or if its record key has anything outside
letters, digits and `.-_:~`. Rename those in the web app and rehearse
again, or accept losing them.

**Owner drift.** `knot-migrate` refuses the whole switchover when the
`acl` table and `repo_keys` record different owners for a repository.
The drift section prints both DIDs, one repository per line, as
`<repo> acl <did>, repo_keys <did>`. Settle each repository in the old
knot's database, either by deleting the `acl` rows for the wrong owner
or by correcting `repo_keys.owner_did`, then rehearse again. An extra
`acl` owner marker beside the owner in `repo_keys` doesn't block
anything; `knot-migrate` reports it and discards it.

**Room on disk.** Every disk measurement happens at `<target>/repos`,
where your repositories end up. Point `--target` at a directory whose
parent already exists, and mount or create the disk you mean to fill
before you rehearse. A rehearsal against your root filesystem measures
your root filesystem. Under `copy`, the default, your existing
repositories stay where they are, and `room to copy` counts a second
copy of every repository it adopts. `--consume-source` moves them
instead, in seconds, with no extra room on disk, and works only where
source and target are on one filesystem and the process can write the
old scan path. Once they've moved, only a filesystem snapshot taken
beforehand brings them back, even from a switchover that stopped
halfway. `knot-migrate` refuses before it writes anything, so your
repositories never end up split across two trees.

:::note

If you ran Secure Mode, each repository tree has a per-owner uid, so
each owner can read only their own. Root can read all of them.
`knot-migrate` refuses outright when it can't read a source path, and
lists every such repository in the skip list with the error behind it.
It rehearses everything else first either way, and reports that you need
root alongside whatever else is outstanding. It skips a path that
doesn't exist at all, as usual. `--skip-unreadable` migrates the rest
and leaves those repositories on the old knot, which is what you want
when root can't read them either, as with a dead disk or a stale network
mount. `--consume-source` empties the old scan path of every repository
it could read, so running it alongside `--skip-unreadable` leaves only
the unreadable repositories on the old knot.

:::

## Migrate

**Step 1.** Stop and disable the old knot, so SQLite checkpoints its WAL
and no reboot can take port 5555 back from knot 2. Leave it installed
for [Roll back](#roll-back):

```sh
sudo systemctl disable --now knotserver
```

**Step 2.** Copy the database through a read-only connection, so the log
stays untouched, and keep the copy until the switchover is settled.
`knot-migrate` never writes to the source database; the copy covers
anything else that goes wrong on the day, and [Roll back](#roll-back)
has the restore command:

```sh
sudo sqlite3 "file:/home/git/knotserver.db?mode=ro" \
  ".backup /var/tmp/knotserver-cutover.db"
```

**Step 3.** Run the same command you rehearsed, without `--dry-run`,
then give the tree to the user the service runs as, since root wrote all
of it:

```sh
sudo chown -R git:git /var/lib/knot
```

`knot-migrate` writes your repositories, a `config.toml`, the imported
host key, the sealed key store, and `repo-signing-keys.json`. That last
file holds every repository's private key in the clear, the same keys
your old database stored, so move it somewhere safe and off the server
once the migration is done. Towards the end of the copy, install
[`knot.service`](https://tangled.org/did:plc:j5hmlfdrwkvtxm7cjmu7j2is/blob/master/systemd/knot.service)
to `/etc/systemd/system/`, so step 5 is only a start.

**Step 4.** Give port 22 to the knot if you want SSH clone URLs to keep
working without a port number. Follow the order under
[SSH port](/knots/self-hosting/#ssh-port); getting it wrong locks you
out of your own server. Two moves there are migration-only: move
`/etc/ssh/sshd_config.d/authorized_keys_command.conf` outside
`sshd_config.d`, keeping it for rolling back, and uncomment
`ssh_listen_addr` in `/var/lib/knot/config.toml` and set it to
`"[::]:22"`.

**Step 5.** Start the knot and follow the log as it rebuilds the index
from the meta-repo, until `index ready` and then `listening on`:

```sh
sudo systemctl enable --now knot
sudo journalctl -fu knot
```

The knot rebuilds the index before it accepts a connection.
[Install with systemd](/knots/self-hosting/#install-with-systemd) covers
editing the unit for a different user, a different binary path, or an
LFS store outside `/var/lib/knot`.

Both knots serve HTTP on port 5555 by default, so a reverse proxy
already aimed at the old knot needs no changes. Configure the proxy in
the knot anyway: the knot rate-limits by the address a request arrives
from, and until you do, every user arrives from the proxy. In
`/var/lib/knot/config.toml`, set `xrpc.trusted_proxy_header` to the
header your proxy appends, and `xrpc.trusted_proxies` to the address it
connects from. [TLS](/knots/self-hosting/#tls) covers both. An empty
`trusted_proxies` makes the knot honor the header from every address, so
fill it in whenever anything but your proxy can connect to port 5555,
and keep 5555 off the public internet either way.

## Migrate on NixOS

Steps 1 and 2 are the same. The `knot-rs` module replaces the rest, so
configure it as
[Install on NixOS](/knots/self-hosting/#install-on-nixos) describes. Set
`settings.git.object_format` to whatever you passed `--object-format`,
since the module defaults to `sha256` where the migration defaults to
`sha1`.

Run the migration before your first rebuild. A knot that starts on an
empty state directory serves no repositories and generates a host key of
its own, which `knot-migrate` then refuses to overwrite. A rebuild
starts the knot as soon as the module is enabled, so to put the module
in place before you migrate, add this line first:

```nix
systemd.services.knot-rs.wantedBy = lib.mkForce [];
```

The knot then stays stopped until you start it by hand. Migrate,
`chown`, run `systemctl start knot-rs`, and delete the line at your next
rebuild.

If the knot already started once, `--force-host-key` writes the imported
key over the one it generated. The fingerprint everyone cached from the
old knot is the one that comes back, so only users who connected while
knot 2 served its own key see a change. The `config.toml` that
`knot-migrate` writes is only a record of what it chose; the knot reads
the module's config file.

Run the migration, hand the tree to the module's user, `knot` (the Go
module used `git`), and rebuild. The `--source-repos` and `--hostname`
flags replace `--env-file`, since the Go module configures the old knot
through systemd and never writes an env file. Append `--dry-run` to
rehearse first, as often as you like:

```sh
nix build .#knot-migrate
sudo sh -c 'set -a; . /etc/knot/knot.env; set +a; exec ./result/bin/knot-migrate \
  --source-db    /home/git/knotserver.db \
  --source-repos /home/git \
  --hostname     knot.example.com \
  --host-key     /etc/ssh/ssh_host_ed25519_key \
  --plc-url      https://plc.directory \
  --target       /var/lib/knot'
sudo chown -R knot:knot /var/lib/knot
sudo nixos-rebuild switch
```

The source paths above are the Go module's defaults, where `stateDir` is
`/home/git` and `repo.scanPath` is the state directory itself. If you
changed either, read your values from `services.tangled.knot`.
[Verify the migration](#verify-the-migration) and everything after it
apply unchanged, with `systemctl status knot-rs` in place of `knot`.

## Verify the migration

```sh
curl -s https://knot.example.com/xrpc/_health
curl -s https://knot.example.com/xrpc/org.tangled.knot.describeKnot
ssh-keyscan -t ed25519 knot.example.com
```

The health endpoint should return `{"version":"knot 2.0.0"}`,
`org.tangled.knot.describeKnot` should return the knot's DID and
version, and the keyscan (add
`-p 2222` if the knot isn't on port 22) should match the fingerprint
your users already have. Then clone a repository anonymously, and push
to a repository you own.

:::note

Knot 2 takes SSH keys from each user's PDS on an hour's lease, where the
old knot kept a copy that could outlive the record. If someone's push
stops working, check that their key record is still in their PDS, that
they have re-added the key in their Tangled settings (which writes it
back), and that the lease has expired since. Lower `keyfill.ttl_secs` if
an hour is too long.

:::

## Roll back

If you ran the migration in the default copy mode, your old data is
exactly where it was. Put `sshd` back on port 22, move
`authorized_keys_command.conf` back into `sshd_config.d`, and start the
old knot:

```sh
sudo systemctl disable --now knot
sudo systemctl enable --now knotserver
```

Restore `/var/tmp/knotserver-cutover.db` over `/home/git/knotserver.db`
only if something wrote to the original; the migration itself never
does. If you used `--consume-source`, your repositories were moved
rather than copied, and only a filesystem snapshot taken before the
migration, or your own script to move them back, restores them.

[Self-hosting a knot](/knots/self-hosting/) covers running knot 2 day to
day, and [Backups and recovery](/self-hosting/backups/) lists what to
keep once the switchover is settled.
