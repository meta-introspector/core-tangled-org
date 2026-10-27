---
title: Importing repositories
description:
  Import a repository from a Git URL or from GitHub (including private
  repositories), follow the import, and keep pushing to two hosts.
---

The [importer](https://tangled.org/repo/migrate) copies a repository's
Git history, branches, and tags from another host into a new repository,
hosted with Tangled or on your own knot. Issues, pull requests, and
other forge data are **not** imported presently.

You don't need the importer if you have the repository locally: create
an empty repository and push to it, as shown in
[Quick start](/docs/quick-start/).

## Importing from a URL

1. Open the importer and choose the URL option.
2. Paste a public Git URL, such as `https://example.com/repository.git`.
3. Set the name, an optional description, and the knot to import into
   (your saved knots).
4. Start the import.

Tangled checks that the source is reachable, then your knot fetches it
directly.

## Importing from GitHub

The GitHub importer handles public and private repositories:

1. Head to the [importer](https://tangled.org/repo/migrate).
2. Authorize the importer to grant read access to your GitHub account.
3. Configure repositories and migrate them!

Read the [Migrating from GitHub](/docs/migrating-from-github/) guide for
more.
