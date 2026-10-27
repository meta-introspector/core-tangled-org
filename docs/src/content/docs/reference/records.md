---
title: Records
description:
  Every org.tangled.* record type, where it is stored, and its record
  key rule, plus the legacy sh.tangled.* records still in use.
---

Tangled data lives in AT Protocol records. Each record is stored either
in a **user's PDS** (things a person owns: profile, stars, follows) or
in the **repository DID's account on its knot** (things about a
repository: issues, pull requests, comments). Schemas are in
[`lexicons/org/tangled/`](https://tangled.org/tangled.org/core/tree/master/lexicons/org/tangled).

```sh
$ curl "https://knot.example.com/xrpc/com.atproto.repo.listRecords?repo=did:plc:repoxyz&collection=org.tangled.track.ticket&limit=1"
```

Records in a repository account are written through the knot
(`com.atproto.repo.createRecord` and friends, or by the knot itself).
The knot checks the caller's permission and stamps the record with
`x-tngl-editor`, the DID of the account that made the change.
[Data Model](/docs/architecture/data-model/) explains why the split exists.

Location key:

- **User PDS**: the author's own account.
- **Repo account**: the repository DID's account, hosted by its knot.
- **Knot account**: the Knot has an overarching DID, hosting the Knot-level records such as membership (offers).
- **Not a record**: a schema for an object or event that is never stored
  in a PDS.

## Repositories

| NSID                             | Stored in        | Record key      | Purpose                                                                                                                                                                                                                                                   |
| -------------------------------- | ---------------- | --------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `org.tangled.repo.manifest`      | Repo account     | `self`          | Repository metadata (description, website, topics, spindle DID, fork or import source) and the `declaration {owner, name}` half of the ownership claim. Written by the knot.                                                                              |
| `org.tangled.repo.declaration`   | User PDS (owner) | Repository slug | The owner's half of the claim: `{repo: repoDid}`. A repository is listed under `owner/slug` only while manifest and declaration agree.                                                                                                                    |
| `org.tangled.graph.collaborator` | Repo account     | Invitee DID     | Collaboration offer. Indexed by bobbin. The repo owner will create it by sending a request to `com.atproto.repo.createRecord` with this NSID, conversely removing it with `deleteRecord`; the knot grants collaborator access from the record's presence. |
| `org.tangled.label.definition`   | Repo account     | any             | A label in the repository's catalogue: `{name, color}`.                                                                                                                                                                                                   |

## Knots

- **`org.tangled.knot.member`**: a membership offer record, under the holistic Knot-level "account", where the rkey is the member's DID. An admin will create it using our generic `com.atproto.repo.createRecord` XRPC API and conversely removing it with `deleteRecord`; the knot grants member access from the record's presence.

## Issues and pull requests

| NSID                                      | Stored in           | Record key               | Purpose                                                                                                                                                                                      |
| ----------------------------------------- | ------------------- | ------------------------ | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `org.tangled.track.ticket`                | Repo account        | TID (minted by the knot) | An issue, or a pull request when `targetBranch` is set. Holds title, body, state (`open`, `closed`, `completed`) and labels. Only the author or a maintainer can change state.               |
| `org.tangled.review.patch`                | Repo account        | The record's own CID     | One immutable revision of a pull request: `{ticket, base, head}` commit IDs, plus an optional `source` naming the repo DID and branch it came from. Each resubmission adds a patch.          |
| `org.tangled.repo.review.unspecced.round` | User PDS (reviewer) | TID                      | A review verdict on a pull: `commented`, `approved`, `changes-required` or `dismissed`. Unstable; its NSID doesn't match its file path (`lexicons/org/tangled/review/unspecced/round.json`). |
| `org.tangled.track.unspecced.milestone`   | —                   | TID                      | Placeholder with no fields.                                                                                                                                                                  |

## Discussion and reactions

| NSID                            | Stored in    | Record key               | Purpose                                                                                                                                                    |
| ------------------------------- | ------------ | ------------------------ | ---------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `org.tangled.feed.comment`      | Repo account | TID (minted by the knot) | A comment on a ticket, patch or string, with optional `replyTo`. Images and video attach through the markdown `blobs`.                                     |
| `org.tangled.feed.reaction`     | Repo account | TID (minted by the knot) | An emoji reaction on a record. Create and delete only.                                                                                                     |
| `org.tangled.graph.attestation` | User PDS     | TID                      | The author's claim that a knot-written record is really theirs: `{subject, change}` where `change` is the COB change ID, from the write's `x-tngl-change`. |

## Social graph

| NSID                            | Stored in | Record key  | Purpose                                                                                 |
| ------------------------------- | --------- | ----------- | --------------------------------------------------------------------------------------- |
| `org.tangled.actor.profile`     | User PDS  | `self`      | Profile: avatar, bio, links, location, pronouns, pinned repositories, `isOrganization`. |
| `org.tangled.feed.star`         | User PDS  | TID         | Star on a repository DID or a record.                                                   |
| `org.tangled.feed.subscription` | User PDS  | TID         | Subscription to a repository or a thread; `ignore` mutes it. Drives notifications.      |
| `org.tangled.graph.follow`      | User PDS  | Subject DID | Follow another account.                                                                 |
| `org.tangled.graph.vouch`       | User PDS  | Subject DID | `vouch` or `denounce` another account, with a reason and up to 10 evidence links.       |

## Keys and strings

| NSID                               | Stored in | Record key          | Purpose                                                                                                                                                                                                        |
| ---------------------------------- | --------- | ------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `org.tangled.key.sshKey`           | User PDS  | TID                 | SSH public key with `usages` `auth` and/or `sign`. Written by web key settings and GitHub import. The knot authenticates pushes with keys whose `usages` include `auth` (or omit `usages`); bobbin indexes it. |
| `org.tangled.key.unspecced.gpgKey` | User PDS  | TID                 | GPG public key. Unstable.                                                                                                                                                                                      |
| `org.tangled.snippet.string`       | User PDS  | any (TID preferred) | A string (gist): description plus one text file blob up to 1 MB.                                                                                                                                               |

## Git

| NSID                          | Stored in    | Record key | Purpose                                                                                                                                                          |
| ----------------------------- | ------------ | ---------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `org.tangled.git.refs`        | Repo account | `self`     | Snapshot of every ref and the default branch, rewritten by the knot after each push. Knotmirror syncs from it. Spindle reads the default branch from it.         |
| `org.tangled.git.pushEvent`   | Not a record | —          | Signed push frame `{repo, pusher, edits, options}` on the knot's `com.atproto.sync.subscribeRepos`. Signed with the repository key so relays can renumber `seq`. |
| `org.tangled.git.receivePack` | Not a record | —          | No-op procedure that exists as the OAuth permission scope for git push.                                                                                          |

## CI

Spindle owns these. They are served over the spindle's XRPC and never
written to a PDS.

| NSID                                                      | Purpose                                                                                                                                                                        |
| --------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `org.tangled.ci.pipeline`                                 | One CI run: repository DID, trigger, commit, optional fork source, and workflows with status (`pending`, `scheduled`, `running`, `failed`, `timeout`, `cancelled`, `success`). |
| `org.tangled.ci.workflow`                                 | A workflow definition and the triggers it listens to.                                                                                                                          |
| `org.tangled.ci.trigger.manual`                           | Manual trigger `{repo, commit, ref, inputs}`.                                                                                                                                  |
| `org.tangled.ci.trigger.schedule`                         | Cron trigger `{repo, commit, ref, scheduledAt}`, the default branch's head at the scheduled minute.                                                                            |
| `org.tangled.event.push`, `org.tangled.event.pullRequest` | Trigger type markers.                                                                                                                                                          |

## Shared objects

Embedded in other records, never stored alone: `org.tangled.git.oid`,
`org.tangled.embed.commit`, `org.tangled.embed.unspecced.file`,
`org.tangled.markup.markdown` (text up to 256 KiB plus blobs),
`org.tangled.markup.embed.image`, `org.tangled.markup.embed.video`,
`org.tangled.label.defs`, `org.tangled.repo.defs`.

## Legacy `sh.tangled.*` records

These older collections are still written or read by part of the current
stack. Records under `org.tangled.*` replace them over time.

| NSID                                                                                                                                                                                                                                                                           | Stored in        | Written by                                                                                      | Read by                                                                                              |
| ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ | ---------------- | ----------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------- |
| `sh.tangled.repo`                                                                                                                                                                                                                                                              | User PDS (owner) | No current writer; replaced by `org.tangled.repo.manifest` and `declaration`                    | The knot's `org.tangled.repo.deleteRepo`, which refuses while one exists under the repository's name |
| `sh.tangled.git.ref`                                                                                                                                                                                                                                                           | Repo account     | Obsolete; the knot deletes old ones and writes the `org.tangled.git.refs/self` snapshot instead | Not used by current services                                                                         |
| `sh.tangled.repo.issue`                                                                                                                                                                                                                                                        | User PDS         | Web, when the repository's knot lacks the `knot-social-writes` capability                       | Not indexed by bobbin (hydrant filters `org.tangled.*`)                                              |
| `sh.tangled.feed.comment`                                                                                                                                                                                                                                                      | User PDS         | Web, same fallback                                                                              | Not indexed by bobbin                                                                                |
| `sh.tangled.repo.artifact`                                                                                                                                                                                                                                                     | User PDS         | CI release recipes                                                                              | Bobbin                                                                                               |
| `sh.tangled.repo.pull`, `sh.tangled.repo.issue.comment`, `sh.tangled.repo.pull.comment`, `sh.tangled.string`, `sh.tangled.label.op`, `sh.tangled.repo.collaborator`, `sh.tangled.knot.member`, `sh.tangled.spindle.member`, `sh.tangled.git.refUpdate`, `sh.tangled.publicKey` | —                | Obsolete                                                                                        | Not used by current services                                                                         |

[Status](/docs/status/) tracks the remaining gaps, and
[XRPC Methods](/docs/reference/xrpc/) lists the APIs that read and write
these records.
