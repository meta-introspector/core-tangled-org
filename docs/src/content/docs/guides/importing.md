---
title: Importing repositories
description:
  Import a repository from a Git URL or from GitHub (including private
  repositories), follow the import, and keep pushing to two hosts.
---

The importer at `/repo/migrate` copies a repository's Git history,
branches, and tags from another host into a new repository, hosted with
Tangled or on your own knot. Issues, pull requests, and other forge data
are **not** imported.

You don't need the importer if you have the repository locally: create
an empty repository and push to it, as shown in
[Quick start](/quick-start/).

## Importing from a URL

1. Open `/repo/migrate` and choose the URL option.
2. Paste a public Git URL, such as `https://example.com/repository.git`.
3. Set the name, an optional description, and the knot to import into
   (your saved knots).
4. Start the import.

Tangled checks that the source is reachable, then your knot fetches it
directly. Only public URLs work this way; there is no field for
credentials.

## Importing from GitHub

The GitHub flow handles public and private repositories, several at a
time:

1. **Connect your account**: install or authorize Tangled's GitHub App.
2. **Authorize the importer**: allow Tangled to create repositories on
   your behalf.
3. **Choose repositories**, set the name, description, and knot for
   each, and start.

Private repositories are cloned with your GitHub token, including Git
LFS objects. Your GitHub credentials never reach your knot, and stored
credentials are wiped after one hour.

## Following an import

Each repository moves through these states:

| Status                   | Meaning                                                              |
| ------------------------ | -------------------------------------------------------------------- |
| `queued`                 | Waiting to start. Each account can have 2 active imports by default. |
| `cloning`                | A private source is being cloned.                                    |
| `importing`              | Your knot is fetching the repository.                                |
| `completed`              | Done; the repository opens.                                          |
| `failed`                 | Something went wrong; the row links to the import logs.              |
| `authorization_required` | A private import lost its GitHub credential.                         |

The import list and the repository page both show progress. You can
close the page; imports keep running. An import is cut off after 55
minutes, and by default sources whose pack is larger than 256 MiB are
refused.

## Pushing to two hosts

An import is a one-time copy; it doesn't keep syncing. To keep another
host and Tangled in step, push to both from your clone. One remote with
two push URLs updates both on every push:

```sh
git remote set-url --add --push origin git@github.com:alice/my-project.git
git remote set-url --add --push origin git@knot.example.com:alice.tngl.sh/my-project
```

```sh
$ git remote -v
origin  git@github.com:alice/my-project.git (fetch)
origin  git@github.com:alice/my-project.git (push)
origin  git@knot.example.com:alice.tngl.sh/my-project (push)
```

Git reports each destination separately; a failure on one host doesn't
roll back the other. Branch deletions aren't propagated, and Git won't
reconcile branches that moved independently on both hosts, so fetch from
the one you treat as primary.
