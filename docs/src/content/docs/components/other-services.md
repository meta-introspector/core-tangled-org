---
title: Other services
description:
  Web, deliberi, migrator, organization accounts, pocket, zoekt,
  camo/avatar/ogre and sites.
---

Around the knot, spindle, [bobbin](/docs/components/bobbin/) and
[knotmirror](/docs/components/knotmirror/) sit smaller services. Knot and
spindle operators run none of them; a self-hosted network picks what it
needs.

| Service                                                | What it does                                             | Self-hostable                |
| ------------------------------------------------------ | -------------------------------------------------------- | ---------------------------- |
| [web](#web)                                            | The SvelteKit frontend                                   | Yes                          |
| [deliberi](#deliberi)                                  | Signup, emails, notifications, commit-email verification | Yes                          |
| [migrator](#migrator)                                  | Imports repos from other forges                          | Yes, optional                |
| [tranquil-gate + Tranquil PDS](#organization-accounts) | Organization accounts                                    | Yes, optional                |
| [pocket](#pocket)                                      | Per-user preferences (saved knots and spindles)          | Yes, optional                |
| [zoekt](#zoekt)                                        | Code search                                              | Yes, optional                |
| [camo, avatar, ogre](#camo-avatar-and-ogre)            | Image proxy, avatars, social cards                       | Optional, Cloudflare Workers |
| [sites](#sites)                                        | Static sites on `*.tngl.io` and `*.tngl.sh`              | No, only we run it           |
| email-did, status, sitemap                             | Email lookup, status page, sitemaps                      | No, only we run them         |

## Web

The web app (`web/`, SvelteKit) is the UI. We run it at `tangled.org`,
and anyone can deploy it. It has no database: it reads from bobbin and
writes records straight to your PDS or the repo's knot.

**Sign-in.** It is a browser-side atproto OAuth client: your PDS issues
DPoP-bound tokens that stay in the browser; the server only sees cookies
with your current DID and handle. Multiple accounts are supported. Every
call to a Tangled service carries a short-lived service-auth JWT minted
by your PDS, scoped to one method (`lxm`) and one audience (`aud`).
Client metadata is served at `/oauth-client-metadata.json`, built from
the request origin.

| Feature                                                                               | Talks to                                               |
| ------------------------------------------------------------------------------------- | ------------------------------------------------------ |
| Repos, profiles, timeline, issues, pulls, search                                      | Bobbin (`/xrpc/*`, proxied through the web origin)     |
| Code, commits, diffs, blame, merge checks                                             | Bobbin, forwarded to knotmirror                        |
| Profile, follows, stars, vouches, strings, SSH keys, subscriptions, repo declarations | Your PDS                                               |
| Issues, pulls, patches, comments, reactions, label definitions                        | The repo's knot (`com.atproto.repo.*`, aud = repo DID) |
| Create, fork, delete repo; collaborators; default branch; merge; knot invites         | The repo's knot                                        |
| Pipelines, logs, secrets, webhooks                                                    | The repo's spindle                                     |
| Signup, emails, notifications                                                         | [Deliberi](#deliberi)                                  |
| Imports                                                                               | [Migrator](#migrator)                                  |
| Organizations                                                                         | [tranquil-gate](#organization-accounts)                |
| Saved knots and spindles                                                              | Pocket, through bobbin                                 |
| Reports                                                                               | Your PDS, proxied to the moderation labeler            |

After each write the app calls `org.tangled.bobbin.awaitRecord`; if
bobbin is slow it shows "Saved, but the appview has not caught up yet."
After a knot write it also writes an `org.tangled.graph.attestation`
record to your PDS.

**Knot social writes.** Before writing a collaborative record, the app
calls the knot's `org.tangled.knot.describeKnot` (cached five minutes).
If the knot advertises `knot-social-writes`, the record goes to the
repo's account on the knot; otherwise the app falls back to legacy
`sh.tangled.*` records in your PDS.

**Adapters.** `web/vite.config.ts` picks one at build time: Node
(default; `web/Containerfile` runs `node build` on port 3000, the one to
self-host) or Cloudflare (`SVELTE_ADAPTER=cloudflare`,
`WRANGLER_CONFIG`; `/xrpc/*` and sitemaps use `BOBBIN` and `SITEMAP`
service bindings).

```sh
docker build -f web/Containerfile \
  --build-arg VITE_OAUTH_CLIENT_ID=https://code.example.com/oauth-client-metadata.json \
  --build-arg VITE_OAUTH_REDIRECT_URI=https://code.example.com/oauth/callback \
  web
```

Runtime settings (`web/src/lib/server/config.ts`). SvelteKit only hands the server
variables declared in `web/src/env.ts`, so a new one is added there too:

| Variable                                                                           | Purpose                                         |
| ---------------------------------------------------------------------------------- | ----------------------------------------------- |
| `BOBBIN_URL`                                                                       | Bobbin origin (default `http://127.0.0.1:8090`) |
| `DELIBERI_URL`, `MIGRATOR_URL`                                                     | Deliberi and migrator                           |
| `DELEGATION_URL`, `DELEGATION_DID`, `DELEGATION_HANDLE_DOMAIN`                     | Organization accounts                           |
| `PRIMARY_KNOT`, `PRIMARY_SPINDLE`                                                  | Defaults in the new-repo form                   |
| `CAMO_URL`, `CAMO_SHARED_SECRET`, `AVATAR_URL`, `AVATAR_SHARED_SECRET`, `OGRE_URL` | Image proxy, avatars, social cards (optional)   |
| `TURNSTILE_SITE_KEY`                                                               | Signup captcha                                  |
| `MODERATION_SERVICE_DID`                                                           | Where reports go                                |

For a private network, also set `VITE_HANDLE_RESOLVER_URL` and
`VITE_PLC_DIRECTORY_URL` at build time. Service-auth audiences are
derived as `did:web:<host>` from the configured URLs, so each service's
hostname setting must match. Bobbin, knots and spindles must allow CORS
from the web origin.

## Deliberi

Deliberi (`cmd/deliberi`, Go) holds data that doesn't belong on the
protocol: signup, email addresses and notifications, in its own SQLite
database. A network runs one.

**Signup** (only when `DELIBERI_PDS_ADMIN_SECRET` is set): the user
enters an email and passes Cloudflare Turnstile
(`org.tangled.temp.account.beginSignup`); deliberi emails a link to
`/signup/verify`; on `completeSignup` it mints an invite code on the PDS
with admin credentials, creates the account and returns its DID and
handle.

The verify page can send an OAuth `request_uri` along with
`completeSignup`. Tangled's PDS build (`packages.<system>.tangled-pds`)
has an admin-only route, `POST /_preauthorize`, that authorizes it for
the new account, so the user lands on `/welcome` signed in without the
PDS pages. It only does this for client ids listed in
`TANGLED_PREAUTHORIZE_CLIENTS` on the PDS. With any other PDS, or if the
route refuses, the user signs in through the PDS as before.

**Notifications.** Deliberi reads hydrant's `/subscribe` for
`org.tangled.repo.manifest`, `org.tangled.track.ticket`,
`org.tangled.feed.comment`, `org.tangled.feed.star` and
`org.tangled.graph.follow`, plus @mentions. For repo-owned records, the
actor is the `x-tngl-editor` DID. Recipients come from bobbin's
`org.tangled.temp.notification.listRecipients` (everyone with an
`org.tangled.feed.subscription` on the subject). Email digests go
through Resend, only to a verified primary address: the dispatcher runs
every five minutes and waits ten minutes after a notification.

**Committer resolution.** `sh.tangled.identity.resolveCommitters`
returns a DID with its verified emails, used to attribute commits. Only
DIDs in `DELIBERI_TRUSTED_SERVICE_DIDS` may call it;
[tranquil-gate](#organization-accounts) is one.

| Variable                                                                     | Purpose                                                     |
| ---------------------------------------------------------------------------- | ----------------------------------------------------------- |
| `DELIBERI_HOSTNAME`                                                          | Required; gives `did:web:<host>`, the service-auth audience |
| `DELIBERI_LISTEN_ADDR`                                                       | Listener (default `:6565`)                                  |
| `DELIBERI_DB_PATH`                                                           | SQLite database                                             |
| `DELIBERI_JETSTREAM_ENDPOINT`                                                | Record feed (hydrant `/subscribe`)                          |
| `DELIBERI_BOBBIN_API_URL`                                                    | Bobbin, for recipients and repo lookups                     |
| `DELIBERI_BASE_URL`                                                          | Web origin used in email links                              |
| `DELIBERI_PDS_HOST`, `DELIBERI_PDS_USER_DOMAIN`, `DELIBERI_PDS_ADMIN_SECRET` | Account creation                                            |
| `DELIBERI_RESEND_API_KEY`, `DELIBERI_RESEND_SENT_FROM`                       | Email delivery                                              |
| `DELIBERI_TURNSTILE_SECRET_KEY`, `DELIBERI_TURNSTILE_VERIFY_URL`             | Signup captcha; siteverify defaults to Cloudflare           |
| `DELIBERI_TRUSTED_SERVICE_DIDS`                                              | Comma-separated callers allowed to resolve committers       |

On NixOS use `nix/modules/deliberi.nix` with secrets in
`environmentFile`. In our deployment, deliberi also mirrors emails into
the KV namespace behind the email-did worker.

## Migrator

The migrator (`cmd/migrator`, Go) imports repos from GitHub or any git
URL into a knot, driven by the web app's `/repo/migrate` page. It does
not move repos between knots.

1. The user grants the migrator atproto OAuth; until then calls fail
   with `GrantRequired`.
2. The web app calls `org.tangled.temp.migrator.createTask` with up to
   50 jobs (`{name, knotDid, sourceUrl, description, private}`) and a
   `requestId` for idempotent retries.
3. **Public source:** the migrator probes it (`git ls-remote`, pack size
   on GitHub) and asks the knot to create the repo with the source URL
   as an external source (`org.tangled.repo.createRepo`). The knot
   fetches it itself.
4. **Private source:** the migrator clones it with the user's GitHub
   token, including LFS, and gives the knot a capability URL on its own
   git server (`<migrator>/git/<capability>/<name>.git`). The GitHub
   token never reaches the knot.
5. It polls the knot's refs over git smart HTTP (`ls-refs`) until the
   import has landed refs, then writes the `org.tangled.repo.declaration`
   record to the user's PDS, which is what makes the repo show up under them.

Jobs go `queued` → `cloning` → `importing` → `completed`, `failed` or
`authorization_required`; `retryJob` retries. Two active jobs per owner;
stored GitHub credentials are deleted after an hour. OAuth scopes:

```text
atproto
rpc:org.tangled.repo.createRepo?aud=*
repo:org.tangled.repo.declaration?action=create
```

| Variable                                                                     | Purpose                                                                                       |
| ---------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------- |
| `MIGRATOR_HOSTNAME`                                                          | Required; gives its `did:web`                                                                 |
| `MIGRATOR_PRIVATE_KEY`                                                       | Required; multibase signing key                                                               |
| `MIGRATOR_MASTER_KEY`                                                        | Required; base64 32-byte key encrypting stored credentials (must differ from the private key) |
| `MIGRATOR_LISTEN_ADDR`                                                       | Listener (default `:6767`)                                                                    |
| `MIGRATOR_APP_URL`                                                           | Web origin OAuth returns to                                                                   |
| `MIGRATOR_WORK_DIR`                                                          | Clone scratch space; a dedicated directory at least two levels deep                           |
| `MIGRATOR_JOB_TIMEOUT`, `MIGRATOR_MAX_DISK_BYTES`, `MIGRATOR_MAX_PACK_BYTES` | Limits (55m, 20 GiB, 256 MiB)                                                                 |

The host needs `git` and `git-lfs`. On NixOS use
`nix/modules/migrator.nix`.

## Organization accounts

An organization is an ordinary atproto account controlled by one or more
people, hosted on Tranquil PDS (which supports delegated accounts;
[tangled.org/oppi.li/tranquil-pds](https://tangled.org/oppi.li/tranquil-pds))
and created through tranquil-gate (`crates/tranquil-gate`, Rust). There
is no Tangled-side org ACL: control is PDS delegation.

**Creation.** The web app calls the gate's
`org.tangled.delegation.createAccount` with a service-auth token bound to
`farm.tranquil.delegation.createAccount`, audience Tranquil. The gate
checks the handle sits directly under `GATE_HANDLE_DOMAIN` (Tranquil
doesn't validate handles), isn't reserved, and isn't taken on Tranquil
or any `GATE_HANDLE_PEERS`. With `GATE_REQUIRE_VERIFIED_EMAIL`
(default), it calls deliberi's `resolveCommitters` and requires a
verified email. Tranquil then creates the delegated account with the
user as controller, and the app writes `org.tangled.actor.profile` with
`isOrganization: true`. Tranquil caps accounts per controller.

**Members** are Tranquil controllers, added with the `editor` scope
preset. To act as the org, the web app gets a delegated OAuth session
(`farm.tranquil.delegation.authorize`); records written then belong to
the org's account.

| Variable                                  | Purpose                                                                         |
| ----------------------------------------- | ------------------------------------------------------------------------------- |
| `GATE_BIND`                               | Listener (default `:3100`)                                                      |
| `GATE_DID`, `GATE_SIGNING_KEY`            | The gate's `did:web` and secp256k1 key (secret); serves `/.well-known/did.json` |
| `GATE_TRANQUIL_URL`, `GATE_TRANQUIL_DID`  | The Tranquil PDS                                                                |
| `GATE_HANDLE_DOMAIN`, `GATE_HANDLE_PEERS` | Allowed handle domain and other PDSes checked for collisions                    |
| `GATE_DELIBERI_URL`, `GATE_DELIBERI_DID`  | Deliberi, for the email check                                                   |
| `GATE_REQUIRE_VERIFIED_EMAIL`             | Default true                                                                    |

The gate's DID must be in `DELIBERI_TRUSTED_SERVICE_DIDS`; the web app
needs `DELEGATION_URL`, `DELEGATION_DID` and `DELEGATION_HANDLE_DOMAIN`.
On NixOS use `nix/modules/tranquil-gate.nix`.

## Pocket

Pocket stores preferences that aren't records, such as saved knots and
spindles. Clients call `com.bad-example.pocket.getPreferences` and
`putPreferences` through bobbin, which forwards to `BOBBIN_POCKET_URL`.
Without it, those methods are disabled and saved hosts aren't
remembered.

## Zoekt

Code search uses two programs sharing an index directory:

- `zoekt-tngl-indexserver` clones repos from their knots and builds
  shards tagged with the repo DID. It listens on `:6060`; its admin
  endpoints (`/admin/enqueueIndex`, `/admin/forceIndex`) are
  **unauthenticated**, so keep it private. NixOS module:
  `nix/modules/zoekt-tnglserver.nix`.
- `zoekt-webserver -rpc` serves queries; bobbin's
  `org.tangled.temp.search.searchCode` reaches it at
  `BOBBIN_CODESEARCH_ZOEKT_URL`.

`prefill-zoekt` enqueues repo DIDs in bulk.

## Camo, avatar and ogre

Cloudflare Workers deployed with `wrangler`. The web app works without
them, minus proxied images, avatars and link previews.

- **camo** proxies images in rendered markdown, hiding readers' IPs.
  URLs are `/<hmac>/<hex-url>`, signed with `CAMO_SHARED_SECRET` (shared
  with the web app).
- **avatar** fetches and caches profile avatars, signed with
  `AVATAR_SHARED_SECRET`. Set `PLC_DIRECTORY_URL` on a private network.
- **ogre** renders Open Graph cards for repos, issues and pull requests
  (`OGRE_URL`).

## Sites

The sites worker serves static sites from R2 on `*.tngl.io` and
`*.tngl.sh`, mapping domains to repos through KV. It is tied to our
Cloudflare account, as are the other workers only we run: **email-did**
(email-to-DID lookups from deliberi's KV, for commit attribution),
**status** (status.tangled.org) and **sitemap** (daily sitemaps from
hydrant).

[Choosing what to run](/docs/self-hosting/) explains which services a
self-hosted network needs, and
[Run an index](/docs/self-hosting/indexer/)
walks through a deployment.
