---
title: Glossary
description:
  Terms used across Tangled, AT Protocol and the Tangled services.
tableOfContents: false
---

Short definitions of the names Tangled uses, with a link to the page
that explains each one.

## AT URI

The address of one record: `at://<account DID>/<collection>/<rkey>`. See
[Identifiers](/docs/reference/identifiers/#at-uris-and-record-keys).

## Attestation

An `org.tangled.graph.attestation` record in a user's PDS that confirms
a record the knot wrote on their behalf, pinned to the COB change ID.
See [Records](/docs/reference/records/#discussion-and-reactions).

## aud

The audience claim of a service-auth token: the DID of the service (or
repository) the token is meant for. See
[Security Model](/docs/architecture/security/).

## Bobbin

The service behind the [Tangled API](/docs/reference/bobbin/). It replays
hydrant into in-memory indexes and serves lists, counts, search and
proxied git reads. Anyone can self-host it.

## Collaborative object (COB)

A signed, append-only change graph stored in git under `refs/cobs/`. The
knot keeps members, collaborators, tickets and comments as COBs and
derives the repository's atproto records from them. See [Knot](/docs/knots/).

## Collaborator

An account the repository owner has granted push access to one
repository. Recorded on the knot, not in the collaborator's PDS. See
[Access and Collaborators](/docs/guides/access/).

## Contribution policy

Per-repository setting on the knot deciding who may open issues, pull
requests and comments: `anyone`, `members` or `collaborators`. Separate
from push access. See [Access and Collaborators](/docs/guides/access/).

## Declaration

`org.tangled.repo.declaration`, the record in the owner's PDS that
claims a repository DID under a slug. One half of the ownership claim;
the manifest is the other. See
[Identity and Repository DIDs](/docs/architecture/identity/).

## Deliberi

The service that sends notifications and email, handles signup and email
verification, and resolves committer emails to DIDs. See
[Deliberi](/docs/components/other-services/#deliberi).

## DID

A permanent identifier for an account, repository or service. Tangled
uses `did:plc` for users and repositories and `did:web` for services.
See [Identity and Repository DIDs](/docs/architecture/identity/).

## did:web

A DID derived from a hostname, with its document served at
`/.well-known/did.json`. Knots and spindles use one, such as
`did:web:knot.example.com`.

## Firehose

A live stream of signed repository changes
(`com.atproto.sync.subscribeRepos`). A knot's firehose also carries
`org.tangled.git.pushEvent` frames. See
[How Data Moves](/docs/architecture/data-flow/).

## Handle

A readable account name such as `alice.example.com` that resolves to a
DID. Changing it rewrites nothing.

## Hydrant

The indexer that collects `org.tangled.*` records from PDSes and knots,
stores them, and replays them to bobbin, knotmirror, deliberi and
spindle. See [Hydrant and Bobbin](/docs/components/bobbin/).

## Interdiff

The difference between two revisions of the same pull request, so
reviewers see only what changed since they last looked. See
[Pull Requests](/docs/guides/pull-requests/).

## Knot

A git server that hosts repositories, enforces push access, and acts as
the PDS for each repository DID it hosts. Anyone can run one. See
[Knot](/docs/knots/).

## Knotmirror

A read-mostly copy of every repository's git data. It answers git reads
for bobbin and performs merges and branch deletes by pushing to the
knot. See [Knotmirror](/docs/components/knotmirror/).

## lxm

The method claim of a service-auth token: the one XRPC method the token
may call, such as `org.tangled.git.receivePack`. See
[Security Model](/docs/architecture/security/).

## Manifest

`org.tangled.repo.manifest/self`, the record in the repository's own
account holding its metadata and the `{owner, name}` it claims. See
[Data Model](/docs/architecture/data-model/).

## Member

An account a knot admits to create repositories. Membership doesn't
grant access to anyone else's repositories. See [Knot](/docs/knots/).

## Mill

A spindle running in `mill` role: it places jobs on executor spindles
and runs nothing itself. See
[Spindle Internals](/docs/spindles/architecture/).

## NSID

A namespaced name for a record type or XRPC method, such as
`org.tangled.track.ticket`. Names with `temp` are unstable. See
[XRPC Methods](/docs/reference/xrpc/).

## Patch

`org.tangled.review.patch`, one immutable revision of a pull request:
base and head commits. Resubmitting adds a patch. See
[Pull Requests](/docs/guides/pull-requests/).

## PDS

Personal Data Server, the host of an account's records. Your PDS holds
your profile, stars and follows; a knot is the PDS for its repositories.

## Pipeline

One CI run on a spindle for a commit and trigger. Owned by the spindle,
not stored as a record. See
[Runs, Logs, and Artifacts](/docs/spindles/runs/).

## PLC

The directory that resolves and updates `did:plc` identities. A knot
submits the operations for the repository DIDs it mints.

## Record key (rkey)

The last segment of an AT URI, unique within one collection of one
account. Ticket rkeys are what appear in issue and pull request URLs.

## Repository DID

A repository's own `did:plc`, separate from its owner's. It survives
renames and transfers, and the knot holds its keys. See
[Identity and Repository DIDs](/docs/architecture/identity/).

## Round

A review verdict on a pull request (`approved`, `changes-required`,
`commented`, `dismissed`), stored in the reviewer's PDS. Unstable.

## Service auth

A short-lived JWT minted by your PDS that lets a service act for you on
one method (`lxm`) at one service (`aud`). Every authenticated Tangled
call uses it. See [Security Model](/docs/architecture/security/).

## Spindle

Tangled's self-hostable CI runner. A repository chooses one. See
[What Spindles Do](/docs/spindles/).

## String

A shareable text snippet (like a gist), stored as
`org.tangled.snippet.string` in your PDS.

## Ticket

`org.tangled.track.ticket`, the record for both issues and pull
requests. A ticket with `targetBranch` set is a pull request. See
[Pull requests](/docs/guides/pull-requests/).

## Vouch

`org.tangled.graph.vouch`, a public statement that you trust (`vouch`)
or distrust (`denounce`) another account. It changes no permissions. See
[Vouch network](/docs/guides/vouching/).

## x-tngl-editor

A field the knot stamps on records it stores for a repository, naming
the account that made the change. The repository DID owns the record;
`x-tngl-editor` says who wrote it. See
[Data Model](/docs/architecture/data-model/).
