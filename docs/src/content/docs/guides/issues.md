---
title: Issues and labels
description:
  Open, edit, close and label issues, mention people, react, and
  subscribe to threads.
---

Issues live under a repository's **Issues** tab
(`/<owner>/<repo>/issues`). Issues are stored with the repository on its
knot, with you recorded as the author, so the knot decides who may write
them and the discussion stays with the code.

```text
https://tangled.org/alice.tngl.sh/my-project/issues/new
```

## Opening an issue

**New issue** asks for a title and a markdown body. If you control an
organization account, you can choose to open it as the organization. You
are subscribed to the issue automatically.

Whether you can open one depends on the repository's
[contribution policy](/guides/access/#contribution-policy): `anyone`,
knot `members`, or `collaborators` only. When the policy shuts you out,
the knot refuses the write with a message asking you to contact the
repository owner.

## Editing, closing and deleting

| Action              | Who                                                          |
| ------------------- | ------------------------------------------------------------ |
| Edit title and body | The author, the repository owner, collaborators, knot admins |
| Close or reopen     | The author, the repository owner, collaborators, knot admins |
| Delete              | The author, the repository owner, collaborators, knot admins |
| Comment, react      | Anyone the contribution policy admits                        |

The web app shows the close and reopen buttons to the author, the owner
and collaborators. Knot admins can moderate any repository on their
knot, but the web app doesn't show them these controls yet.

An author whose access was later removed by a policy change can still
delete their own issues and comments, but can no longer edit them.

## Comments and mentions

Comments are markdown and can be edited by their author. Replies nest
under the comment they answer. Type `@` followed by a handle to mention
someone; the editor suggests people already in the thread. Mentioned
users get a notification if they have mention notifications turned on
([Notifications and email](/guides/notifications/)).

## Reactions

Issues and comments take reactions from a fixed set: 👍 👎 😆 🎉 🫤 ❤️
🚀 👀. Click a reaction again to remove it. The list of who reacted is
public.

## Subscribing

**Subscribe** on an issue (or on a whole repository) sends you
notifications for new comments and state changes. The subscription is
saved to your account. You can unsubscribe from the same button.

## Labels

Labels are defined per repository, and **only the owner can define
them**: **Settings → General → Labels → Add label**, with a name and a
color. Each label is identified by a slug of its name
(`Good first issue` becomes `good-first-issue`). A deleted label's slug
can't be reused for a new label, and deleting a label removes it from
every issue and pull request.

The owner and collaborators apply labels from the sidebar of an issue or
pull request. The knot only accepts labels that are defined in that
repository.

[Pull requests](/guides/pull-requests/) use the same tools for
discussion.
