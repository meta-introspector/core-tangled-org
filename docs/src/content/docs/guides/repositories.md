---
title: Repositories
description:
  Create, fork, clone, browse, configure, rename and delete repositories
  on Tangled.
---

A Tangled repository is a git repository on a knot. The knot stores the
git data and the repository's issues and pull requests; your account
links you to it as the owner. Every repository is public.

```sh
git clone git@tangled.org:alice.tngl.sh/my-project
```

## Creating a repository

Use **New repository** (`/repo/new`).
[Quick start](/quick-start/#create-a-repository) lists the fields. If
you control an organization account, the owner selector next to the name
lets you create the repository under the organization instead.

The name becomes the URL: `https://tangled.org/<owner-handle>/<name>`.
Names are unique per owner, ignoring case.

## Where the repository lives

The knot holds the git data, the issues and pull requests. You can't
move a repository between knots from the web app, so decide up front:

- **Host with Tangled** on `knot1.tangled.sh`, the default. Nothing to
  set up.
- **Self-host your own knot** to keep the data on hardware you control.
  See [Self-hosting a knot](/knots/self-hosting/), then add it in
  **Settings → Knots**.

If the knot refuses to create the repository (you aren't a member, or
the name is taken), the web app shows the knot's error and nothing is
created.

## Forking

**Fork** on a repository page (`/<handle>/<repo>/fork`) opens the
creation form with the name and description filled in. The fork can be
hosted with Tangled or on your own knot; it copies the git data from the
original and remembers it as the fork's source. Pull requests from forks
are limited; see [Pull requests](/guides/pull-requests/#limits).

## Importing

**Migrate** (`/repo/migrate`) imports a repository from GitHub or from
any git URL, hosted with Tangled or on your own knot.
[Importing repositories](/guides/importing/) covers it.

## Clone URLs

The **Clone** menu shows two forms of each URL. The named form follows
the current owner handle and repository name. The permalink form uses
the repository DID and keeps working after a rename.

| Transport | Named                                          | Permalink                            |
| --------- | ---------------------------------------------- | ------------------------------------ |
| HTTPS     | `https://tangled.org/alice.tngl.sh/my-project` | `https://tangled.org/did:plc:abc123` |
| SSH       | `git@tangled.org:alice.tngl.sh/my-project`     | `git@tangled.org:did:plc:abc123`     |

The SSH host is the knot's hostname, except for `knot1.tangled.sh`,
which is reached through `tangled.org`. For a repository on
`knot.example.com`, use `git@knot.example.com:alice.tngl.sh/my-project`.
A trailing `.git` is accepted on the named form but not on the DID form.

Pushing needs an SSH key in your account and push access to the
repository ([Access and collaborators](/guides/access/)). Some refs
under `refs/` are reserved by the knot for its own bookkeeping, and
pushes to them are refused.

The Clone menu also offers `.tar.gz` and `.zip` archives of the current
ref.

## Browsing

All of these work with any branch, tag or commit as `<ref>`:

| Path                                   | Shows                                                       |
| -------------------------------------- | ----------------------------------------------------------- |
| `/<owner>/<repo>`                      | Readme, file list, language breakdown, latest commit status |
| `/<owner>/<repo>/tree/<ref>/<path>`    | A directory                                                 |
| `/<owner>/<repo>/blob/<ref>/<path>`    | A file with syntax highlighting, and a blame view           |
| `/<owner>/<repo>/raw/<ref>/<path>`     | The raw file                                                |
| `/<owner>/<repo>/history/<ref>/<path>` | Commits that touched a file                                 |
| `/<owner>/<repo>/commits/<ref>`        | Commit log                                                  |
| `/<owner>/<repo>/commit/<sha>`         | One commit and its diff                                     |
| `/<owner>/<repo>/commit/<sha>.patch`   | The commit as `git format-patch` output                     |
| `/<owner>/<repo>/commit/<sha>.diff`    | The commit's diff only                                      |
| `/<owner>/<repo>/branches`, `/tags`    | Branches and tags                                           |

`.patch` and `.diff` need a full or abbreviated commit hash, not a
branch name. They don't work for a root commit yet, which has no parent
to diff against.

## Settings

**Settings** appears for the owner and for collaborators. Collaborators
see the default branch and pipeline secrets; everything else is
owner-only.

| Setting                      | Where                | Who                  |
| ---------------------------- | -------------------- | -------------------- |
| Description, website, topics | General              | Owner                |
| Default branch               | General              | Owner, collaborators |
| Labels                       | General              | Owner                |
| Spindle                      | Pipelines            | Owner                |
| Pipeline secrets             | Pipelines            | Owner, collaborators |
| Collaborators                | Access               | Owner                |
| Webhooks                     | Hooks                | Owner                |
| Rename, delete               | General, Danger zone | Owner                |

Changing the spindle discards the repository's existing CI statuses and
logs, which live on the old spindle. [Secrets](/spindles/secrets/) and
[Webhooks](/spindles/webhooks/) cover the CI settings.

## Renaming

**Settings → General → Rename** changes the name in URLs. Git remotes
using the old named URL stop working; the page lists the DID-based URLs,
which don't change. The repository's issues, pull requests and stars all
stay attached.

## Deleting

**Settings → General → Delete** asks you to type the repository name,
then asks the knot to delete the repository. This deletes the git data,
issues and pull requests on the knot and can't be undone. It can take a
few seconds for the repository to disappear from Tangled. If the knot
refuses, you see "The record is gone, but `<knot>` did not delete
`<name>`", and the repository stays on the knot until the owner or a
knot admin deletes it there.

[Access and collaborators](/guides/access/) covers who can push, and
[Identifiers and Git URLs](/reference/identifiers/) lists every
identifier form.
