---
title: Project status
description:
  What is stable, what is unstable, the known gaps in the current stack,
  and the components it replaced.
---

Tangled is mid-migration from a single Go appview and Go knot to a set
of smaller services: knot2, hydrant, bobbin, gitmirror, deliberi,
spindle and the SvelteKit web app. This page lists what you can rely on,
what may still change, and what doesn't work yet.

## Stable

- **Git hosting on knot2**: clone and push over SSH and HTTPS, by name
  or repository DID, LFS, forks and imports by URL.
- **Repository identity**: repository DIDs, the manifest and declaration
  claim, and `org.tangled.*` record schemas outside `unspecced` and
  `temp`.
- **Repository records on the knot**: tickets, comments, reactions,
  labels and patches written through the knot with `x-tngl-editor`.
- **Spindle CI**: workflows, the microVM and nixery engines, secrets,
  caching, scheduled runs, mill/executor deployments.
- **Knot configuration** ([Knot Configuration](/reference/knot-config/))
  and **spindle configuration**
  ([Spindle Configuration](/reference/spindle-config/)).

## Unstable

Anything with `temp` or `unspecced` in its NSID can change or disappear
without notice:

- `org.tangled.temp.*`: knot invite and admin routes, git reads on
  gitmirror, notifications and account APIs on deliberi, migrator,
  spindle webhooks, quotas and moderation, code search, patch listing.
- `sh.tangled.git.temp.*` and `sh.tangled.git.temp2.*`: git reads
  proxied through bobbin.
- `org.tangled.key.unspecced.gpgKey`,
  `org.tangled.repo.review.unspecced.round`,
  `org.tangled.track.unspecced.milestone`,
  `org.tangled.embed.unspecced.file`.

Most bobbin read methods still carry `sh.tangled.*` names and may be
renamed to `org.tangled.*`. [XRPC Methods](/reference/xrpc/) marks each
one.

## Known gaps

| Gap                                                                                                                                                                                                                  | Impact                                                                                                           |
| -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------- |
| Sites have no backend. The web UI claims domains through `org.tangled.temp.site.*`, which only the obsolete appview implements; repository sites settings are mocked.                                                | Configuring a site in the new UI does nothing. Existing sites are still served.                                  |
| Spindle finds its repositories through the legacy `sh.tangled.repo` record's `spindle` hostname. The manifest stores the spindle as a DID, which spindle doesn't read.                                               | Setting a repository's spindle only takes effect through the legacy record, which new repositories don't have.   |
| Repository settings (description, website, topics, spindle) and rename edit the legacy `sh.tangled.repo` record; `createRepo` never writes one, and rename never calls the knot's `sh.tangled.repo.rename`.          | These saves fail for newly created repositories.                                                                 |
| Spindle ingests only legacy `sh.tangled.repo.pull` and `pull.status` records, not `org.tangled.track.ticket` or `review.patch`.                                                                                      | Pull requests opened in the current web app don't trigger `pull_request` workflows or `pull_request:*` webhooks. |
| Spindle membership is read from `sh.tangled.spindle.member`, which only the obsolete appview writes.                                                                                                                 | Spindle owners can't add members from the current web app.                                                       |
| Migrator still writes legacy `sh.tangled.repo` records and calls the Go knot's `sh.tangled.repo.create`, which knot2 doesn't serve.                                                                                  | Imports onto a knot2 knot fail at repository creation.                                                           |
| Migrator's `retryJob` API has no UI, and imports are a one-time copy.                                                                                                                                                | A failed import job can't be retried from the web app; imported repositories don't keep mirroring the source.    |
| No NixOS module for bobbin, hydrant or web; `services.tangled.knotmirror` still runs the Go knotmirror next to gitmirror.                                                                                            | The read side and frontend run as containers only.                                                               |
| Account settings for handle change, password, delete and deactivate are mocked.                                                                                                                                      | Those buttons don't change your account; use your PDS directly.                                                  |
| Fork pull requests can't be opened (the knot needs base and head commits in the target repository), patch-based pull requests are refused, and there are no stacked pull requests.                                   | Push a branch to the target repository to propose changes; fork-PR CI approval is unreachable.                   |
| Resubmitting a pull request and "delete source branch" aren't wired in the web app.                                                                                                                                  | New revisions can't be created from the UI.                                                                      |
| Review comments can't be pinned to commits or lines.                                                                                                                                                                 | Reviews are thread comments only.                                                                                |
| Collaborator "invites" grant access immediately on knot2; there is no accept step.                                                                                                                                   | The UI's invite wording overstates the flow.                                                                     |
| The default contribution policy is `collaborators`, and the web app has no control to change it.                                                                                                                     | Strangers can't open issues, pull requests or comments on a default repository.                                  |
| The web app writes tickets and comments to the knot only when the knot advertises `knot-social-writes`; otherwise it falls back to legacy `sh.tangled.repo.issue` and `sh.tangled.feed.comment` records in your PDS. | On older knots, new issues and comments aren't indexed by bobbin and don't show up.                              |
| Commit signature verification only exists in the obsolete appview.                                                                                                                                                   | No current service verifies signed commits or shows a verified badge.                                            |
| Repository search is a placeholder ("Repository search is coming soon.").                                                                                                                                            | Use code search or the global search instead; actor typeahead works.                                             |
| Notification settings offer "Issue closed" and "Pull request merged" toggles, but deliberi never emits state-change notifications.                                                                                   | Those toggles do nothing.                                                                                        |
| Bobbin proxies some git methods (`org.tangled.temp.git.getBranch`, `getTag`, `mergeCommit`, `sh.tangled.git.temp.formatPatch`, `listLanguages`) that gitmirror doesn't serve.                                        | Those calls fail unless a legacy knotmirror sits in front of gitmirror.                                          |
| The knot authenticates SSH pushes against `sh.tangled.publicKey`, not `org.tangled.key.sshKey`.                                                                                                                      | Keys must be published as `sh.tangled.publicKey` (the web key settings do this).                                 |

## Replaced components

| Obsolete                                                                                      | Replaced by                                                                                                                                                  |
| --------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| Go appview (`appview/`, `cmd/appview`, `nix/modules/appview.nix`)                             | hydrant (collects records), bobbin (read API), gitmirror (git reads and merges), deliberi (notifications, email, signup), spindle (webhooks), web (frontend) |
| Go knot (`knotserver/`, `cmd/knot`, `nix/modules/knot.nix`, `systemd/knotserver.service`)     | knot2 (`knot-server`, `services.tangled.knot-rs`, `systemd/knot.service`). Migrate with `knot-migrate`.                                                      |
| `sh.tangled.repo` as the repository record                                                    | `org.tangled.repo.manifest` in the repository account plus `org.tangled.repo.declaration` in the owner's PDS                                                 |
| `sh.tangled.repo.issue`, `sh.tangled.repo.pull` and their comment records in the author's PDS | `org.tangled.track.ticket`, `org.tangled.review.patch` and `org.tangled.feed.comment` in the repository account                                              |
| `sh.tangled.git.refUpdate` and the knot `/events` stream                                      | `org.tangled.git.pushEvent` on `com.atproto.sync.subscribeRepos`, plus `org.tangled.git.refs`                                                                |
| Go knotmirror                                                                                 | gitmirror (Rust)                                                                                                                                             |
| `sh.tangled.knot.member`, `sh.tangled.repo.collaborator` records                              | Membership and collaborators kept on the knot as collaborative objects                                                                                       |

[Migrating to Knot 2](/knots/migrating-to-knot-2/) and
[Upgrade Notes](/reference/migrations/) cover moving off the old
components.
