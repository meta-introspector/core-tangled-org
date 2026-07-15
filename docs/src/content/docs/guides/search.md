---
title: Search
description:
  Search code across Tangled or inside one repository, and find people
  by handle.
---

Open `/search?type=code&q=<query>` or use the search box in the header.

```text
https://tangled.org/search?type=code&q=lang:Go+parseManifest
```

## Code search

Code search finds matching lines across repositories and groups them by
file, showing the branches and commit each match comes from. You must be
signed in.

Plain words match file contents; the language list in the sidebar adds a
`lang:<Language>` filter to the query. Results load 50 at a time; you
can load more after that.

To search a single repository, use the search tab on the repository
(`/<owner>/<repo>/search`). Results never include other repositories.

A repository that was just pushed or imported can take a little while to
show up in code search. Until then, a query returns nothing for it.

## Repository search

The **Repositories** tab at `/search?type=repo` isn't available yet; it
shows "Repository search is coming soon."

## Finding people

When you add a collaborator, sign in, or type `@` in a comment, Tangled
suggests handles as you type. A leading `@` is ignored. Accounts that
have never used Tangled may not be suggested.

[How data moves](/architecture/data-flow/) explains what happens behind
this.
