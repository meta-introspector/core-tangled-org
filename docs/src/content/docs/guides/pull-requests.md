---
title: Pull requests
description:
  Open a pull request from a branch, review it round by round with
  interdiffs, and merge it.
---

A pull request proposes merging one branch into another. It lives under
the repository's **Pulls** tab (`/<owner>/<repo>/pulls`) and is stored
on the repository's knot, with one fixed **round** for each submitted
version of the change.

```sh
git push origin fix-parser
```

For any branch other than the default, the push output includes a link
like
`https://tangled.org/alice.tngl.sh/my-project/pulls/new?source=branch&sourceBranch=fix-parser&targetBranch=main`
that opens the form with both branches filled in.

## Opening a pull request

**New pull** (`/pulls/new`) asks for a source branch, a target branch
(the default branch unless you pick another), a title and a markdown
body. The default branch can't be a source. The form lists the commits
that would be proposed and the diff against the target.

Submitting creates the pull request and its first round, round 0, which
records the merge base of the two branches and the tip of the source
branch. If the knot can't store the round, the pull request isn't
created, so there is never a pull request without a diff. You are
subscribed to the pull request automatically.

Who can open one depends on the repository's
[contribution policy](/guides/access/#contribution-policy). In practice
the source branch must already be in the target repository, which means
you need push access; see [Limits](#limits).

## Rounds

Each round holds a base and a head commit and can't be edited after it
is created. The knot keeps both commits, so a round stays viewable after
the source branch is force-pushed, rebased or deleted.

This separates working on a branch from asking for review. You can push
fixups, squash and rebase as often as you like without changing what
reviewers are reading. When the branch is ready for another look, you
submit a new round, and earlier rounds stay available alongside the
discussion that happened while they were current. A new round is the
whole proposal at that point, not only the commits added since the last
one.

## Reviewing

Every view of a pull request has a URL, so you can link a reviewer to
exactly what you mean:

| Path under `/pulls/<id>/` | Shows                                                            |
| ------------------------- | ---------------------------------------------------------------- |
| `latest`                  | The diff of the newest round                                     |
| `1`                       | The diff of round 1                                              |
| `1/<commit>..<commit>`    | Round 1 narrowed to a range of its commits                       |
| `0..1`                    | The interdiff between rounds 0 and 1: what changed during review |
| `0..1/<change-id>`        | That interdiff narrowed to one Jujutsu change                    |

Start from the interdiff when you return to a pull request you have
already reviewed, and open the full diff when the surrounding code needs
another look. The commit list can show Jujutsu change IDs next to the
commit hashes.

Discussion happens in comments on the pull request: markdown, replies,
mentions and reactions work as they do on [issues](/guides/issues/).
Comments are not attached to specific lines or commits yet.

## Merging

The merge box checks the newest round against the current tip of the
target branch and reports whether it applies cleanly. The repository
owner and collaborators can then **Merge**.

If the target branch hasn't moved since the round's base, the knot
fast-forwards it to the round's head. Otherwise it replays the round's
commits on top of the target branch, committed as the knot's configured
identity, and no merge commit is created. The pull request then moves to
the merged state.

| Error           | Meaning                                                                                                                                                       |
| --------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `MergeConflict` | The round doesn't apply to the current target branch. Rebase the source branch and open a new pull request.                                                   |
| `AlreadyMerged` | The pull request was already merged.                                                                                                                          |
| `ClosedPull`    | The pull request is closed. Reopen it first.                                                                                                                  |
| `NoSuchBranch`  | The target branch was deleted, or the repository has no default branch.                                                                                       |
| `BranchMoved`   | Someone pushed to the target branch during the merge. The pull request is already marked merged, and the knot finishes moving the branch when it next starts. |

The author, the owner and collaborators can close and reopen a pull
request.

## Limits

- **Pull requests from forks don't work yet.** Both commits of a round
  must exist in the target repository, so opening a pull request from a
  fork fails with "the patch's head … isn't a commit in this
  repository". The fork picker in the form is there, but submitting
  fails.
- **No stacked pull requests.** Each pull request is one branch against
  one target.
- **No patch-based pull requests.** Pasting a patch instead of choosing
  a branch is refused with "Patch based PR is currently unsupported."
- **No source branch deletion or fork CI approval in the web app yet.**
  These controls don't appear.

[Access and collaborators](/guides/access/) explains who can merge, and
[Workflow reference](/spindles/workflows/) describes workflow triggers.
