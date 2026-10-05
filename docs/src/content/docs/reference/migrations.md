---
title: Upgrade notes
description:
  Breaking changes and required steps when upgrading a self-hosted knot,
  spindle, or read stack.
---

This page lists changes that need action from people who self-host
Tangled services. Read the section for each service you run before
upgrading it. Newest changes come first within each section.

Routine upgrades need no special steps: stop the service, replace the
binary or image, start it.

## Go knot to knot 2

The Go knot (`knotserver`, built from `cmd/knot`) is obsolete. Its
replacement is knot 2, the Rust `knot-server`, which stores everything
in git and acts as the PDS for each repository's DID. Everything tied to
the Go knot is replaced:

| Obsolete                                              | Replacement                                       |
| ----------------------------------------------------- | ------------------------------------------------- |
| `cmd/knot`, `knot server`                             | `knot-server`                                     |
| NixOS `services.tangled.knot`                         | `services.tangled.knot-rs`                        |
| `systemd/knotserver.service`                          | `systemd/knot.service`                            |
| `KNOT_SERVER_*` environment, SQLite `knotserver.db`   | `config.toml` and `KNOT_*` variables, no database |
| `atcr.io/tangled.org/knot:latest` (still the Go knot) | `atcr.io/tangled.org/knot:2`                      |
| `git` user, `sshd` with `AuthorizedKeysCommand`       | The knot's own SSH server                         |

The switch is not an in-place upgrade. Run `knot-migrate` against your
existing data, which keeps your hostname, repositories, repo DIDs, and
keys. [Migrating to Knot 2](/knots/migrating-to-knot-2/) walks through a
rehearsal, the cutover, and rollback. Take a filesystem snapshot first:
going back after the cutover depends on it.

## Spindle

**Secrets are keyed by repository DID.** On startup, spindle copies each
repository's secrets from the old owner-and-name key to its repo DID,
once per repository, and drops leftover repository rows without a DID.
The copy runs whenever spindle handles a repository record. A fresh
hydrant database has synced no owners, so the first backfill after the
upgrade handles every owner's records and migrates all of them.

**Spindle owns pipeline history.** Runs, logs, retries, and
cancellations are served by the spindle over XRPC. History that was
stored by the old appview was not migrated.

**`SPINDLE_S3_LOG_BUCKET` is deprecated.** Use
`SPINDLE_ARTIFACT_STORES_S3_BUCKET`. Spindle still reads the old name
and logs a warning.

## Appview to hydrant, bobbin, and web

The Go appview (`cmd/appview`, NixOS `services.tangled.appview`) is
obsolete. Its jobs are split:

- [Hydrant](/components/bobbin/) collects records, and bobbin serves the
  read API.
- [Gitmirror](/components/gitmirror/) mirrors git data and computes
  merges.
- [Web](/components/other-services/#web) is the frontend.
- [Deliberi](/components/other-services/#deliberi) owns emails, signup,
  and notifications.

None of the appview's database carries over except deliberi's data. Copy
it once:

```sh
deliberi-migrate appview.db deliberi.db
```

`--cursor-us <timestamp>` sets the feed position deliberi resumes from.
[Running Your Own Index and Frontend](/self-hosting/index-and-frontend/)
covers deploying the replacements.

[Backups and Recovery](/self-hosting/backups/) lists what to snapshot
before any of these upgrades.
