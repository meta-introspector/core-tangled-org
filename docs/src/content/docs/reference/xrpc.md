---
title: XRPC methods
description:
  Every XRPC method in the current stack, grouped by the service that
  implements it, with its auth requirement.
---

Each Tangled service serves its own XRPC methods at
`https://<host>/xrpc/<nsid>`. The namespace of a method does not tell
you which service implements it; this page does.

```sh
$ curl https://knot.example.com/xrpc/org.tangled.knot.describeKnot
```

Auth column:

- **none**: public.
- **service auth**: a short-lived atproto service-auth JWT from the
  caller's PDS (`com.atproto.server.getServiceAuth`), with `aud` = the
  service DID and `lxm` = the method NSID. See
  [Security Model](/architecture/security/).
- **repo service auth**: as above, but `aud` is the repository DID.
- **optional**: works anonymously; a token adds viewer-specific data.

:::caution

Methods with `temp` in their NSID (`org.tangled.temp.*`,
`sh.tangled.git.temp.*`, `sh.tangled.git.temp2.*`) are **unstable**.
They can change or disappear without notice.

:::

## Knot

Served by `knot-server`. Knot write methods are also rate-limited per
account.

### Service

| Method                          | Auth | Purpose                                                                                                                    |
| ------------------------------- | ---- | -------------------------------------------------------------------------------------------------------------------------- |
| `org.tangled.knot.describeKnot` | none | Knot DID, version and capabilities (`tangled1.0`, `knot-acl`, `repo-did-input`, `atproto-firehose`, `knot-social-writes`). |
| `sh.tangled.owner`              | none | The first admin DID.                                                                                                       |
| `_health`                       | none | Version; `503` when the LFS store is unwritable.                                                                           |

### Membership and moderation

| Method                                                                                          | Auth                       | Purpose                                                                                                              |
| ----------------------------------------------------------------------------------------------- | -------------------------- | -------------------------------------------------------------------------------------------------------------------- |
| `sh.tangled.knot.addMember` / `removeMember`                                                    | service auth (admin)       | Admit or remove a member.                                                                                            |
| `sh.tangled.knot.listMembers`                                                                   | none                       | List members.                                                                                                        |
| `sh.tangled.knot.ban` / `unban`                                                                 | service auth (admin)       | Blocklist an account.                                                                                                |
| `org.tangled.temp.server.redeemInviteCode`                                                      | service auth               | Join a knot with an invite code. Unstable.                                                                           |
| `org.tangled.temp.server.createInviteCode`                                                      | Basic auth (shared secret) | Operator admin route, served only when `acl.legacy_admin_secret_env` is set. Used by `knot-server admin`. Unstable. |
| `com.atproto.repo.createRecord` / `deleteRecord` on `org.tangled.knot.member` / `org.tangled.knot.block` | service auth (admin) or Basic auth (shared secret) | Admit/remove a member, ban/unban an account. When using a shared secret, the actions are attributed to the first DID in `server.admins`. |

### Repositories

| Method                                                   | Auth                 | Purpose                                                                                               |
| -------------------------------------------------------- | -------------------- | ----------------------------------------------------------------------------------------------------- |
| `org.tangled.repo.createRepo`                            | service auth         | Create a repository, optionally as a fork or import. Mints a repository DID or adopts a reserved one. |
| `sh.tangled.repo.reserveKey`                             | service auth         | Reserve a signing key so the client can publish the repository DID itself.                            |
| `sh.tangled.repo.delete` / `rename`                      | service auth (owner) | Delete or rename.                                                                                     |
| `sh.tangled.repo.setContributionPolicy`                  | service auth (owner) | `anyone`, `members` or `collaborators`.                                                               |
| `sh.tangled.repo.addCollaborator` / `removeCollaborator` | service auth (owner) | Manage collaborators.                                                                                 |
| `sh.tangled.repo.listCollaborators`                      | none                 | List collaborators.                                                                                   |
| `sh.tangled.repo.setDefaultBranch` / `deleteBranch`      | service auth         | Branch management.                                                                                    |
| `sh.tangled.repo.hiddenRef`                              | service auth         | Stage a ref from another repository under `refs/hidden/` for compares.                                |
| `sh.tangled.git.keepCommit`                              | service auth         | Keep a commit reachable.                                                                              |

### Git reads

All **none**: `sh.tangled.repo.tree`, `log`, `branches`, `branch`,
`tags`, `tag`, `blob`, `blame`, `diff`, `compare`, `archive`,
`languages`, `getDefaultBranch`, `describeRepo`,
`sh.tangled.git.listRefs`, `sh.tangled.sync.listRepos`.

### Pull requests

| Method                            | Auth                                 | Purpose                                                                           |
| --------------------------------- | ------------------------------------ | --------------------------------------------------------------------------------- |
| `sh.tangled.repo.pull.merge`      | service auth (owner or collaborator) | Merge a pull's latest patch into its target branch and mark the ticket completed. |
| `sh.tangled.repo.mergeCheck`      | service auth                         | Check whether a patch applies.                                                    |
| `sh.tangled.repo.listCobVersions` | none                                 | Versions of a COB record, `order=desc` for newest first, for attestations.        |

### PDS surface

The knot is the PDS for every repository DID it hosts.

| Method                                                                                                                        | Auth                                                      |
| ----------------------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------- |
| `com.atproto.repo.createRecord`, `putRecord`, `deleteRecord`                                                                  | repo service auth                                         |
| `com.atproto.repo.uploadBlob`                                                                                                 | repo service auth                                         |
| `com.atproto.repo.getRecord`, `listRecords`, `describeRepo`                                                                   | none                                                      |
| `com.atproto.sync.getRepo`, `getLatestCommit`, `getRecord`, `getBlocks`, `listRepos`, `getRepoStatus`, `getBlob`, `listBlobs` | none                                                      |
| `com.atproto.sync.subscribeRepos`                                                                                             | none (WebSocket; adds `org.tangled.git.pushEvent` frames) |
| `com.atproto.server.describeServer`, `com.atproto.identity.resolveHandle`                                                     | none                                                      |

`createRecord` accepts `org.tangled.track.ticket`, `feed.comment`,
`feed.reaction`, `label.definition` and `review.patch`. `putRecord`
requires `swapRecord`.

Git itself is served outside XRPC: smart HTTP (`/info/refs`,
`git-upload-pack`, `git-receive-pack`, `git-upload-archive`, LFS batch)
and SSH. Push auth uses a token bound to `sh.tangled.repo.push`.

## Bobbin

The [Tangled API](/reference/bobbin/), served by bobbin (ours is at
`api.tangled.org`). All methods are **none** unless noted.

| Area                             | Methods                                                                                                                                                                                                                                                                                         |
| -------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Repositories                     | `org.tangled.repo.getRepo`, `getRepos`, `getRepoByName`, `getRepoByRepoDid`, `getReposByRepoDids`, `listRepos`, `countRepos`, `countForks`                                                                                                                                                      |
| Collaborators                    | `org.tangled.repo.listCollaborators`, `countCollaborators`, `listCollaboratorsBy`, `countCollaboratorsBy`, `listCollaboratorInvitesBy`                                                                                                                                                          |
| Tickets                          | `org.tangled.track.getTicket`, `getTickets`, `getTicketView`; `org.tangled.repo.listIssues`, `countIssues`, `listPulls`, `countPulls`                                                                                                                                                           |
| Patches                          | `org.tangled.temp.review.listPatches` (unstable)                                                                                                                                                                                                                                                |
| Feed                             | `org.tangled.feed.listStars`, `countStars`, `getStar`, `listStarsBy`, `countStarsBy`, `listComments`, `countComments`, `listCommentsBy`, `countCommentsBy`, `listReactions`, `countReactions`, `listReactionsBy`, `countReactionsBy`, `getTimeline`; `org.tangled.feed.subscription.getForActor` |
| Graph                            | `org.tangled.graph.listFollows`, `countFollows`, `getFollow`, `listFollowsBy`, `countFollowsBy`; `listNetworkVouches` (optional auth)                                                                                                                                                           |
| Actors                           | `org.tangled.actor.getProfile`, `getProfiles`, `getProfileActivity`, `getTrending`, `searchActorsTypeahead`; `blue.microcosm.identity.resolveMiniDoc`                                                                                                                                           |
| Keys, labels, strings, artifacts | `org.tangled.publicKey.getPublicKey`, `listKeys`, `countKeys`; `org.tangled.label.listDefinitions`, `countDefinitions`; `org.tangled.string.getString`, `listStrings`, `countStrings`; `org.tangled.repo.listArtifacts`, `countArtifacts`, `listArtifactsBy`, `countArtifactsBy`                |
| Search                           | `org.tangled.search.query`; `org.tangled.temp.search.searchCode` (service auth, unstable)                                                                                                                                                                                                       |
| Notifications                    | `org.tangled.temp.notification.listRecipients` (unstable)                                                                                                                                                                                                                                       |
| Utilities                        | `org.tangled.query.enrichResponse` (POST), `org.tangled.bobbin.getCoverage`, `org.tangled.bobbin.awaitRecord`                                                                                                                                                                                   |
| Git (proxied to gitmirror)       | reads: `org.tangled.temp.git.*`, `sh.tangled.git.temp2.*`, `sh.tangled.git.temp.formatPatch`, `listLanguages`; writes: `sh.tangled.git.mergeCommit`, `org.tangled.temp.git.mergeCommit`, `deleteBranch`, `syncFork`                                                                             |
| Preferences (proxied to pocket)  | `com.bad-example.pocket.getPreferences`, `putPreferences`                                                                                                                                                                                                                                       |

## Gitmirror

Internal; reached through bobbin. Reads are **none**. Writes forward the
user's service-auth token, which must be bound to
`sh.tangled.repo.push`, and push to the knot.

| Method                                                                                                                    | Auth                     |
| ------------------------------------------------------------------------------------------------------------------------- | ------------------------ |
| `org.tangled.temp.git.getTree`, `getBlob`, `getEntry`, `getRef`, `getMergeBase`, `getArchive`, `listBranches`, `listTags` | none                     |
| `sh.tangled.git.temp2.getBlame`, `getDiff`, `getInterdiff`, `listCommits`, `mergeCheck`                                   | none                     |
| `sh.tangled.git.mergeCommit`, `org.tangled.temp.git.deleteBranch`, `syncFork`                                             | service auth (forwarded) |

## Spindle

| Method                                                                                                                                                   | Auth         | Purpose                |
| -------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------ | ---------------------- |
| `org.tangled.ci.getPipeline`, `queryPipelines`                                                                                                           | none         | Pipeline status.       |
| `org.tangled.ci.getWorkflowDefinition`, `listWorkflowDefinitions`                                                                                        | none         | Workflow definitions.  |
| `org.tangled.ci.subscribePipelineLogs`                                                                                                                   | none         | Live logs (WebSocket). |
| `sh.tangled.ci.triggerPipeline` / `cancelPipeline`                                                                                                       | service auth | Manual run; cancel.    |
| `org.tangled.secret.addSecret`, `removeSecret`, `listSecrets`                                                                                            | service auth | Repository secrets.    |
| `org.tangled.temp.webhook.createWebhook`, `updateWebhook`, `deleteWebhook`, `toggleWebhook`, `listWebhooks`, `retryDelivery`, `getDeliveriesForWebhooks` | service auth | Webhooks. Unstable.    |
| `org.tangled.temp.spindle.quota.get`, `list`, `set`, `unset`, `usage`                                                                                    | service auth | Quotas. Unstable.      |
| `org.tangled.temp.spindle.moderation.ban`, `unban`, `getBan`, `listBans`                                                                                 | service auth | Bans. Unstable.        |
| `sh.tangled.owner`                                                                                                                                       | none         | Spindle owner DID.     |

Legacy duplicates still served: `sh.tangled.repo.addSecret`,
`removeSecret`, `listSecrets` (service auth) and
`sh.tangled.ci.describeWorkflowDefinition`, `subscribePipelineLogs`,
`queryPipelines`, `getPipeline` (none).

## Deliberi

| Method                                                                                                                                                    | Auth                                 | Purpose                                          |
| --------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------ | ------------------------------------------------ |
| `org.tangled.temp.account.beginSignup`, `resendSignup`, `completeSignup`, `verifyEmail`                                                                   | none                                 | Signup and email verification.                   |
| `org.tangled.temp.account.listEmails`, `addEmail`, `deleteEmail`, `setPrimaryEmail`                                                                       | service auth                         | Account emails.                                  |
| `org.tangled.temp.notification.listNotifications`, `getUnreadCount`, `updateSeen`, `markAllRead`, `markEntityRead`, `getPreferences`, `updatePreferences` | service auth                         | Notifications.                                   |
| `sh.tangled.identity.resolveCommitters`                                                                                                                   | service auth (trusted services only) | DIDs and verified emails for commit attribution. |

All deliberi methods are unstable.

## Migrator

All **service auth**, all unstable:
`org.tangled.temp.migrator.createTask` (may return `428 GrantRequired`),
`getTask`, `listTasks`, `retryJob`, `describeSource`.

## Tranquil gate

| Method                                | Auth                                                          | Purpose                                                                                             |
| ------------------------------------- | ------------------------------------------------------------- | --------------------------------------------------------------------------------------------------- |
| `sh.tangled.delegation.createAccount` | service auth (`lxm` `farm.tranquil.delegation.createAccount`) | Create a delegated (organization) account on a tranquil PDS for a controller with a verified email. |

## Not served by the current stack

The web app calls `org.tangled.temp.site.*` (domain claims) and
`org.tangled.temp.repo.*` site settings, which only the obsolete appview
implements. `org.tangled.webhook.*` and `org.tangled.repo.deleteRepo`
exist as lexicons with no server. See [Project Status](/status/).

[Records](/reference/records/) lists the record types these methods read
and write.
