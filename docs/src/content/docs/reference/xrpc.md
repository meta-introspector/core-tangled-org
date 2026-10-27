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
  [Security Model](/docs/architecture/security/).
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

| Method                          | Auth | Purpose                                                                                                                                                                                                   |
| ------------------------------- | ---- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `org.tangled.knot.describeKnot` | none | Knot DID, wire version and capabilities (`tangled1.0`, `knot-acl`, `repo-did-input`, `atproto-firehose`, `knot-repo-token-mint`, `knot-social-writes`, plus `knot-foster` when the shared secret is set). |
| `_health`                       | none | Version; `503` when the LFS store is unwritable.                                                                                                                                                          |

### Membership and moderation

Members and bans are records in the knot's own account (its `did:web`),
keyed by the subject's DID.

| Method                                                                                                   | Auth                                               | Purpose                                                                                                                                  |
| -------------------------------------------------------------------------------------------------------- | -------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------- |
| `com.atproto.repo.createRecord` / `deleteRecord` on `org.tangled.knot.member` / `org.tangled.knot.block` | service auth (admin) or Basic auth (shared secret) | Admit/remove a member, ban/unban an account. When using a shared secret, the actions are attributed to the first DID in `server.admins`. |
| `com.atproto.repo.listRecords` on `org.tangled.knot.member`                                              | none                                               | List members.                                                                                                                            |
| `org.tangled.temp.server.redeemInviteCode`                                                               | service auth                                       | Join a knot with an invite code. Unstable.                                                                                               |
| `org.tangled.temp.server.createInviteCode`                                                               | Basic auth (shared secret)                         | Operator admin route, served only when `acl.legacy_admin_secret_env` is set. Used by `knot-server admin`. Unstable.                      |

### Repositories

| Method                                                                               | Auth                                                     | Purpose                                                                                                                                               |
| ------------------------------------------------------------------------------------ | -------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------- |
| `org.tangled.repo.createRepo`                                                        | service auth (member, or anyone with `admission = open`) | Create a repository, optionally as a fork or import. Mints a repository DID or adopts a reserved one.                                                 |
| `org.tangled.repo.reserveKey`                                                        | service auth (as `createRepo`)                           | Reserve a signing key so the client can publish the repository DID itself.                                                                            |
| `org.tangled.repo.deleteRepo`                                                        | service auth (owner or admin)                            | Delete. Refused while the owner's `org.tangled.repo.declaration` (or a legacy `sh.tangled.repo` record) for it still exists; admins can pass `force`. |
| `org.tangled.repo.getImportStatus`                                                   | optional repo service auth                               | How far an import from a source got (`fetching`, `present`, `partial` or `failed`) and why it stopped; only the owner and admins see the real reason. |
| `com.atproto.repo.putRecord` on `org.tangled.repo.manifest`                          | repo service auth (owner)                                | Settings and rename: description, website, topics, spindle DID, `contributionPolicy` (`anyone`, `members` or `collaborators`), `declaration.name`.    |
| `com.atproto.repo.createRecord` / `deleteRecord` on `org.tangled.graph.collaborator` | repo service auth (owner)                                | Add or remove a collaborator; the record key is the collaborator's DID.                                                                               |
| `com.atproto.repo.listRecords` on `org.tangled.graph.collaborator`                   | none                                                     | List collaborators.                                                                                                                                   |
| `org.tangled.git.setDefaultBranch`                                                   | repo service auth (owner)                                | Set the default branch.                                                                                                                               |
| `org.tangled.git.deleteBranch`                                                       | service auth (owner or collaborator)                     | Delete a branch.                                                                                                                                      |
| `org.tangled.repo.mintToken`                                                         | repo service auth (owner or collaborator)                | A short-lived token the knot signs for the repository DID, for another service's `aud` and `lxm`. Web uses it for spindle calls.                      |
| `org.tangled.temp.server.handoverRepo` / `cancelHandover`                            | service auth (admin)                                     | Pull a repository's records home from a foster knot, or drop that job. Unstable.                                                                      |
| `org.tangled.temp.server.seedRepo`, `uploadBlob`                                     | Basic auth (shared secret)                               | Foster another knot's repository. Served only when `acl.legacy_admin_secret_env` is set. Unstable.                                                    |

### Git reads

All **none**: `org.tangled.git.getTree`, `listCommits`, `listBranches`,
`getBranch`, `listTags`, `getTag`, `getBlob`, `getEntry`, `getBlame`,
`getDiff`, `getArchive`, `listLanguages`, `listRefs`.

### Pull requests

| Method                                | Auth              | Purpose                                                                                                           |
| ------------------------------------- | ----------------- | ----------------------------------------------------------------------------------------------------------------- |
| `org.tangled.review.submitPatch`      | repo service auth | Add a patch (`base`, `head`, source repo and branch) to a pull's ticket, fetching the head from a fork if needed. |
| `org.tangled.repo.listRecordVersions` | none              | Versions of a record, `order=desc` for newest first, for attestations.                                            |

The knot has no merge method. Web calls `sh.tangled.git.mergeCommit`
on bobbin, knotmirror pushes the result to the knot with your
`org.tangled.git.receivePack` token, and web then sets the ticket to
`completed` with `putRecord`.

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
`feed.reaction`, `label.definition` and the grant collections above;
patches go through `submitPatch`. `putRecord` takes tickets, comments,
label definitions and the manifest, and requires `swapRecord`.

Git itself is served outside XRPC: smart HTTP (`/info/refs`,
`git-upload-pack`, `git-receive-pack`, `git-upload-archive`, LFS batch)
and SSH. Push auth uses a token bound to `org.tangled.git.receivePack`.

## Bobbin

The [Tangled API](/docs/reference/bobbin/), served by bobbin (ours is at
`api.tangled.org`). All methods are **none** unless noted.

| Area                               | Methods                                                                                                                                                                                                                                                                                                                               |
| --------------------------------   | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Repositories                       | `org.tangled.repo.getRepo`, `getRepos`, `getRepoByName`, `getRepoByRepoDid`, `getReposByRepoDids`, `listRepos`, `countRepos`, `listForks`, `countForks`; `org.tangled.temp.repo.getRepoByName` (unstable)                                                                                                                             |
| Collaborators                      | `org.tangled.repo.listCollaborators`, `countCollaborators`, `listCollaboratorsBy`, `countCollaboratorsBy`, `listCollaboratorInvitesBy`                                                                                                                                                                                                |
| Tickets                            | `org.tangled.track.getTicket`, `getTickets`, `getTicketView`; `org.tangled.repo.listIssues`, `countIssues`, `listPulls`, `countPulls`                                                                                                                                                                                                 |
| Patches                            | `org.tangled.temp.review.listPatches` (unstable)                                                                                                                                                                                                                                                                                      |
| Feed                               | `org.tangled.feed.listStars`, `countStars`, `getStar`, `listStarsBy`, `countStarsBy`, `listComments`, `countComments`, `listCommentsBy`, `countCommentsBy`, `listReactions`, `countReactions`, `listReactionsBy`, `countReactionsBy`, `getTimeline`; `org.tangled.feed.subscription.getForActor`                                      |
| Graph                              | `org.tangled.graph.listFollows`, `countFollows`, `getFollow`, `listFollowsBy`, `countFollowsBy`; `listNetworkVouches` (optional auth)                                                                                                                                                                                                 |
| Actors                             | `org.tangled.actor.getProfile`, `getProfiles`, `getProfileActivity`, `getTrending`, `searchActorsTypeahead`; `blue.microcosm.identity.resolveMiniDoc`                                                                                                                                                                                 |
| Keys, labels, strings, artifacts   | `org.tangled.publicKey.getPublicKey`, `listKeys`, `countKeys`; `org.tangled.label.listDefinitions`, `countDefinitions`; `org.tangled.string.getString`, `listStrings`, `countStrings`; `org.tangled.repo.listArtifacts`, `countArtifacts`, `listArtifactsBy`, `countArtifactsBy`                                                      |
| Search                             | `org.tangled.search.query`; `org.tangled.temp.search.searchCode` (service auth, unstable)                                                                                                                                                                                                                                             |
| Notifications                      | `org.tangled.temp.notification.listRecipients` (unstable)                                                                                                                                                                                                                                                                             |
| Utilities                          | `org.tangled.query.enrichResponse` (POST), `org.tangled.bobbin.getCoverage`, `org.tangled.bobbin.awaitRecord`; `/_ready` (not XRPC)                                                                                                                                                                                                   |
| Git reads (proxied to knotmirror)  | `org.tangled.temp.git.getTree`, `getBlob`, `getEntry`, `getRef`, `getBranch`, `getTag`, `getMergeBase`, `getArchive`, `listBranches`, `listTags`, `listCommits`, `listCommitsByRef`; `sh.tangled.git.temp2.getBlame`, `getBlob`, `getDiff`, `getInterdiff`, `mergeCheck`; `sh.tangled.git.temp.formatPatch`, `listLanguages` (legacy) |
| Git writes (proxied to knotmirror) | `sh.tangled.git.mergeCommit`, `org.tangled.temp.git.mergeCommit`, `deleteBranch`, `syncFork`                                                                                                                                                                                                                                          |
| Preferences (proxied to pocket)    | `com.bad-example.pocket.getPreferences`, `putPreferences` (POST)                                                                                                                                                                                                                                                                      |
| Identity (proxied to hydrant)      | `org.tangled.foster.unmarkLiarAccount` (POST, service auth, checked by hydrant)                                                                                                                                                                                                                                                       |

Knotmirror doesn't serve every method bobbin forwards to it: `org.tangled.temp.git.getBranch`, `getTag`, `mergeCommit`, `sh.tangled.git.temp2.getBlob` and `sh.tangled.git.temp.formatPatch` currently fail upstream.

## Knotmirror

Internal; reached through bobbin. Reads are **none**. Writes forward the
user's service-auth token, which must be bound to
`org.tangled.git.receivePack`, and push to the knot.

| Method                                                                                                                    | Auth                     |
| ------------------------------------------------------------------------------------------------------------------------- | ------------------------ |
| `org.tangled.temp.git.getTree`, `getBlob`, `getEntry`, `getRef`, `getMergeBase`, `getArchive`, `listBranches`, `listTags`, `listCommits`, `listCommitsByRef` | none                     |
| `sh.tangled.git.temp2.getBlame`, `getDiff`, `getInterdiff`, `mergeCheck`; `sh.tangled.git.temp.listLanguages`                                                 | none                     |
| `org.tangled.temp.repo.listRecordOrigins`, `sh.tangled.repo.listCobVersions`                                                                                    | none                     |
| `sh.tangled.git.mergeCommit`, `org.tangled.temp.git.deleteBranch`, `syncFork`                                                                                   | service auth (forwarded) |

## Spindle

| Method                                                                                                                                                   | Auth                                 | Purpose                                                           |
| -------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------ | ----------------------------------------------------------------- |
| `org.tangled.ci.getPipeline`, `queryPipelines`                                                                                                           | none                                 | Pipeline status.                                                  |
| `org.tangled.ci.getWorkflowDefinition`, `listWorkflowDefinitions`                                                                                        | none                                 | Workflow definitions.                                             |
| `org.tangled.ci.subscribePipelineLogs`                                                                                                                   | none                                 | Live logs (WebSocket).                                            |
| `org.tangled.ci.triggerPipeline` / `cancelPipeline`                                                                                                      | service auth                         | Manual run; cancel.                                               |
| `org.tangled.secret.addSecret`, `removeSecret`, `listSecrets`                                                                                            | service auth                         | Repository secrets.                                               |
| `org.tangled.temp.webhook.createWebhook`, `updateWebhook`, `deleteWebhook`, `toggleWebhook`, `listWebhooks`, `retryDelivery`, `getDeliveriesForWebhooks` | service auth                         | Webhooks. Unstable.                                               |
| `org.tangled.temp.spindle.quota.get`, `list`, `set`, `unset`, `usage`, `releaseNars`                                                                     | service auth                         | Quotas. Unstable.                                                 |
| `org.tangled.temp.spindle.moderation.ban`, `unban`, `getBan`, `listBans`                                                                                 | service auth                         | Bans. Unstable.                                                   |
| `org.tangled.temp.spindle.allowList.add`, `remove`, `list`                                                                                               | service auth (admin)                 | Accounts whose repos the spindle accepts. Unstable.               |
| `org.tangled.temp.server.createInviteCode` (admin) / `redeemInviteCode`                                                                                  | service auth                         | Invite codes; redeeming one adds you to the allow-list. Unstable. |
| `org.tangled.event.notifyEvent`                                                                                                                          | service auth (the repository's knot) | Push events from a knot.                                          |

## Deliberi

| Method                                                                                                                                                    | Auth                                 | Purpose                                          |
| --------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------ | ------------------------------------------------ |
| `org.tangled.temp.account.beginSignup`, `resendSignup`, `completeSignup`, `verifyEmail`                                                                   | none                                 | Signup and email verification.                   |
| `org.tangled.temp.account.listEmails`, `addEmail`, `deleteEmail`, `setPrimaryEmail`                                                                       | service auth                         | Account emails.                                  |
| `org.tangled.temp.notification.listNotifications`, `getUnreadCount`, `updateSeen`, `markAllRead`, `markEntityRead`, `getPreferences`, `updatePreferences` | service auth                         | Notifications.                                   |
| `sh.tangled.identity.resolveCommitters`                                                                                                                   | service auth (trusted services only) | DIDs and verified emails for commit attribution. |
| `org.tangled.temp.newsletter.signup`                                                                                                                      | none                                 | Newsletter signup without an account.            |
| `org.tangled.temp.account.subscribeNewsletter`, `dismissNewsletter`, `getNewsletterPreference`                                                            | service auth                         | Newsletter preference.                           |

All deliberi methods are unstable.

## Migrator

All **service auth**, all unstable:
`org.tangled.temp.migrator.createTask` (may return `428 GrantRequired`),
`getTask`, `listTasks`, `retryJob`, `describeSource`.

## Tranquil gate

| Method                                 | Auth                                                          | Purpose                                                                                             |
| -------------------------------------- | ------------------------------------------------------------- | --------------------------------------------------------------------------------------------------- |
| `org.tangled.delegation.createAccount` | service auth (`lxm` `farm.tranquil.delegation.createAccount`) | Create a delegated (organization) account on a tranquil PDS for a controller with a verified email. |

## Sites

Served by the `sites` worker.

| Method                                                                                                 | Auth                            | Purpose                                               |
| ------------------------------------------------------------------------------------------------------ | ------------------------------- | ----------------------------------------------------- |
| `org.tangled.temp.site.claimDomain`, `releaseDomain`                                                   | service auth                    | Claim or release the account's sites domain.          |
| `org.tangled.temp.site.getDomainClaim`                                                                 | service auth                    | The account's sites domain.                           |
| `org.tangled.temp.repo.updateSiteConfig`, `disableSite`                                                | service auth (repository owner) | Save or remove a repository's site settings.          |
| `org.tangled.temp.repo.getSiteConfig`, `getDeployHistory`                                              | service auth (repository owner) | Read a repository's site settings and recent deploys. |
| `org.tangled.temp.repo.deploySite`                                                                     | service auth (repository owner) | Redeploy a site.                                      |
| `org.tangled.temp.site.getDomainClaimForDid`, `org.tangled.temp.repo.getDeployContext`, `recordDeploy` | service auth (`sitesd` only)    | Deploy service lookups and results.                   |

## Not served by the current stack

`org.tangled.webhook.*` exists as lexicons with no server.
See [Project Status](/docs/status/).

[Records](/docs/reference/records/) lists the record types these methods read
and write.
