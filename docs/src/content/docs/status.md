---
title: Project status
description:
  What is stable, what is unstable, the known gaps in the current stack,
  and the components it replaced.
---

Tangled is mid-migration from a single Go appview and Go knot to a set
of smaller services: knot2, hydrant, bobbin, knotmirror, deliberi,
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
- **Knot configuration** ([Knot Configuration](/docs/reference/knot-config/))
  and **spindle configuration**
  ([Spindle Configuration](/docs/reference/spindle-config/)).

## Unstable

Anything with `temp` or `unspecced` in its NSID can change or disappear
without notice:

- `org.tangled.temp.*`: knot invite and admin routes, git reads on
  knotmirror, notifications and account APIs on deliberi, migrator,
  spindle webhooks, quotas and moderation, code search, patch listing.
- `sh.tangled.git.temp.*` and `sh.tangled.git.temp2.*`: git reads
  proxied through bobbin.
- `org.tangled.key.unspecced.gpgKey`,
  `org.tangled.repo.review.unspecced.round`,
  `org.tangled.track.unspecced.milestone`,
  `org.tangled.embed.unspecced.file`.

Bobbin's own read methods are `org.tangled.*`, but the git methods it
forwards to knotmirror still carry `sh.tangled.git.*` names and may be
renamed. [XRPC Methods](/docs/reference/xrpc/) marks each one.

## Known gaps

| Gap                                                                                                                                                                                                                  | Impact                                                                                                        |
| -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------- |
| Sites have no backend. The web UI claims domains through `org.tangled.temp.site.*`, which only the obsolete appview implements; repository sites settings are mocked.                                                | Configuring a site in the new UI does nothing. Existing sites are still served.                               |
| Spindle admission is an allow-list kept by the spindle (`org.tangled.temp.spindle.allowList.*` and invite codes); the web app has no UI for it.                                                                      | Spindle owners manage who may use their spindle over XRPC, not from the web app.                              |
| Migrator's `retryJob` API has no UI, and imports are a one-time copy.                                                                                                                                                | A failed import job can't be retried from the web app; imported repositories don't keep mirroring the source. |
| No NixOS module for bobbin, hydrant or web; `services.tangled.knotmirror` can still run the legacy Go knotmirror next to it (`legacy.*`).                                                                            | The read side and frontend run as containers only.                                                            |
| Account settings for handle change, password, delete and deactivate are mocked.                                                                                                                                      | Those buttons don't change your account; use your PDS directly.                                               |
| Fork pull requests can't be opened (the knot needs base and head commits in the target repository), patch-based pull requests are refused, and there are no stacked pull requests.                                   | Push a branch to the target repository to propose changes; fork-PR CI approval is unreachable.                |
| Resubmitting a pull request and "delete source branch" aren't wired in the web app.                                                                                                                                  | New revisions can't be created from the UI.                                                                   |
| Review comments can't be pinned to commits or lines.                                                                                                                                                                 | Reviews are thread comments only.                                                                             |
| Collaborator "invites" grant access immediately on knot2; there is no accept step.                                                                                                                                   | The UI's invite wording overstates the flow.                                                                  |
| The default contribution policy is `collaborators`, and the web app has no control to change it.                                                                                                                     | Strangers can't open issues, pull requests or comments on a default repository.                               |
| The web app writes tickets and comments to the knot only when the knot advertises `knot-social-writes`; otherwise it falls back to legacy `sh.tangled.repo.issue` and `sh.tangled.feed.comment` records in your PDS. | On older knots, new issues and comments aren't indexed by bobbin and don't show up.                           |
| Commit signature verification only exists in the obsolete appview.                                                                                                                                                   | No current service verifies signed commits or shows a verified badge.                                         |
| Repository search is a placeholder ("Repository search is coming soon.").                                                                                                                                            | Use code search or the global search instead; actor typeahead works.                                          |
| Notification settings offer "Issue closed" and "Pull request merged" toggles, but deliberi never emits state-change notifications.                                                                                   | Those toggles do nothing.                                                                                     |
| Bobbin proxies some git methods (`org.tangled.temp.git.getBranch`, `getTag`, `mergeCommit`, `sh.tangled.git.temp2.getBlob`, `sh.tangled.git.temp.formatPatch`) that knotmirror doesn't serve.                        | Those calls fail unless a legacy knotmirror sits in front of knotmirror.                                      |

## Replaced components

| Obsolete                                                                                      | Replaced by                                                                                                                                                  |
| --------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| Go appview (`appview/`, `cmd/appview`, `nix/modules/appview.nix`)                             | hydrant (collects records), bobbin (read API), knotmirror (git reads and merges), deliberi (notifications, email, signup), spindle (webhooks), web (frontend) |
| Go knot (`knotserver/`, `cmd/knot`, `nix/modules/knot.nix`, `systemd/knotserver.service`)     | knot2 (`knot-server`, `services.tangled.knot-rs`, `systemd/knot.service`). Migrate with `knot-migrate`.                                                      |
| `sh.tangled.repo` as the repository record                                                    | `org.tangled.repo.manifest` in the repository account plus `org.tangled.repo.declaration` in the owner's PDS                                                 |
| `sh.tangled.repo.issue`, `sh.tangled.repo.pull` and their comment records in the author's PDS | `org.tangled.track.ticket`, `org.tangled.review.patch` and `org.tangled.feed.comment` in the repository account                                              |
| `sh.tangled.git.refUpdate` and the knot `/events` stream                                      | `org.tangled.git.pushEvent` on `com.atproto.sync.subscribeRepos`, plus `org.tangled.git.refs`                                                                |
| Go knotmirror (now `knotmirror-legacy`)                                                       | knotmirror (Rust)                                                                                                                                            |
| `sh.tangled.knot.member`, `sh.tangled.repo.collaborator` records                              | Membership and collaborators kept on the knot as collaborative objects                                                                                       |

[Upgrading to Knot 2](/docs/upgrading/knot-2/) and
[Upgrading knots and spindles](/docs/upgrading/knots-and-spindles/) cover moving off the old
components.
