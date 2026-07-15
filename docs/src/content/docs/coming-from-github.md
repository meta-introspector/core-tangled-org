---
title: Coming from GitHub
description:
  How GitHub concepts map onto Tangled, and where the models differ.
---

Most of what you do on GitHub has a direct counterpart on Tangled. Git
itself is unchanged: commits, branches, tags and remotes work the same.
What differs is who stores what: your account, your git data, and your
CI can each live on a different server. Tangled is
[federated](/architecture/federation/): those servers can be run by
different people, including you, and still work together.

## Concept mapping

| GitHub          | Tangled                                       | Difference                                                                                                                                             |
| --------------- | --------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------ |
| Account         | atproto account on any PDS                    | Sign up for a `*.tngl.sh` account or sign in with an existing one, such as a Bluesky account. Your identity is a DID, not a row in Tangled's database. |
| Repository      | Repository with its own DID, hosted on a knot | Host it with Tangled or on your own knot. The repo DID stays the same across renames.                                                                  |
| github.com      | tangled.org                                   | Shows repositories and discussion from many accounts and knots. You can also self-host the whole thing.                                                |
| Fork            | Fork                                          | A full copy, hosted with Tangled or on your own knot, independent of the original's knot.                                                              |
| Issue           | Issue                                         | Stored on the repository's knot, with your account recorded as the author.                                                                             |
| Pull request    | Pull request with rounds                      | Each submission is a fixed round. Reviewers compare rounds with an interdiff.                                                                          |
| Labels          | Labels                                        | Defined per repository by the owner.                                                                                                                   |
| Actions         | Spindle workflows                             | YAML in `.tangled/workflows/`, run on a Nixery container or microVM engine. Not compatible with Actions syntax.                                        |
| Actions secrets | Spindle secrets                               | Stored on the repository's spindle.                                                                                                                    |
| Webhooks        | Webhooks                                      | Served by the spindle.                                                                                                                                 |
| Stars, follows  | Stars, follows                                | Stored in your own account. Tangled adds vouches.                                                                                                      |
| Organizations   | Organization accounts                         | A separate atproto account that members control through delegation, not a permission layer inside Tangled.                                             |
| Collaborators   | Collaborators                                 | Granted per repository by the owner and enforced by the knot.                                                                                          |
| Gists           | Strings                                       | Snippets stored in your account.                                                                                                                       |
| Pages           | Sites                                         | Static sites served from a repository. Site settings can't be changed right now; see [Sites](/sites/).                                                 |
| Importer        | Import                                        | Imports git data from GitHub or any git URL.                                                                                                           |

## Accounts

GitHub hosts every account itself. On Tangled, your account lives with
an account provider (a PDS), and Tangled is one app that uses it. If you
sign up with Tangled you get a handle like `alice.tngl.sh`. If you
already have an atproto account, sign in with that handle instead; there
is nothing to link.
[Identity and repository DIDs](/architecture/identity/) explains handles
and DIDs.

## Repositories and hosting

On GitHub, the website and the git server are one service. On Tangled,
the git server is a **knot**, and anyone can run one. Host repositories
with Tangled on the knots we run, or on your own knot; the web app shows
both the same way. Clone URLs name the knot:
`git@tangled.org:alice.tngl.sh/project` for the knots we run,
`git@knot.example.com:alice.tngl.sh/project` for another.

Issues and pull requests are stored on the same knot as the code, not in
your account. That keeps a project's discussion with the project, and
the knot enforces who may write it.

## Pull requests

A GitHub pull request tracks a moving branch: force-push and the old
commits disappear from the review. A Tangled pull request is a series of
**rounds**. Each submission records a fixed base and head commit,
earlier rounds stay readable, and reviewers can view an interdiff
between any two rounds. [Pull requests](/guides/pull-requests/) covers
the workflow and its current limits.

## CI

Workflows live in `.tangled/workflows/*.yml` and run on a **spindle**:
run CI with Tangled, or run your own spindle. The syntax is Tangled's
own, so an Actions workflow won't run unchanged.
[Writing workflows](/spindles/writing-workflows/) has working examples.

## Moving over

**Import** (`/repo/migrate`) copies a repository from GitHub, including
private ones through the Tangled GitHub App, or from any public git URL.
It moves git data: commits, branches and tags. It does not convert
issues, pull requests, Actions workflows, secrets, branch rules or Pages
settings. [Importing repositories](/guides/importing/) has the details,
and [Quick start](/quick-start/) shows how to push both to GitHub and
Tangled from one remote.
