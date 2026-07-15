---
title: Following, stars, and vouches
description:
  Follow people, star repositories, vouch for or denounce accounts, and
  read the timeline, trending list, and profile activity.
---

Follows, stars, and vouches are small public records saved in your own
account. Tangled gathers them from every account to show counts, the
timeline, trending repositories, and the trust context shown next to
people. Undoing one deletes it from your account.

## Following

Select **Follow** on a profile. You can follow an account at most once.
The followed account gets a "new follower" notification, subject to
their [preferences](/guides/notifications/).

Profiles show follower and following counts. Follows also decide what
appears in your timeline.

## Stars

Select the star button on a repository to star it. The star list on
`/<owner>/<repo>/stars` shows everyone who starred it. The repository
owner gets a "repository starred" notification.

Stars point at the repository itself rather than its name, so renaming
the repository keeps its stars.

## Vouches and denouncements

A vouch is a public, attributed statement about another account. Open a
profile, select **Vouch**, choose **Vouch** or **Denounce**, and
optionally add:

- a reason, up to 256 characters, and
- up to ten links to issues or pull requests you cite as evidence.

You hold at most one statement per account. Changing your mind replaces
it; removing the statement deletes it.

When you are signed in, profiles and issue or pull request participants
show viewer-relative context: your own statement about the person, plus
statements made by people you have vouched for. Denouncing someone does
not pull them into that network. Two viewers can see different context
for the same account.

:::caution

Reasons and evidence are public data in your account. Anyone can read
them, independent of any web app. Don't put private reports or personal
information in them.

::: Vouches do not grant or remove anything. They don't add knot
membership, collaborator access, push or merge rights, and they don't
hide anyone's issues or pull requests. Access is controlled separately,
see [Access and collaborators](/guides/access/).

## Timeline and trending

The home page and `/timeline` show recent stars, follows, and repository
events from the network, plus a list of trending repositories. It can
take a few seconds for a new action to appear.

## Profiles and activity

A profile at `/<handle>` lists the account's repositories and strings,
follower, following, star, and vouch counts, and an activity view
covering recent months: repositories created, issues and pull requests
opened, and a commit heatmap.

A commit counts toward your profile when its author email is one of your
**verified** emails, or is your DID itself. Commits made with any other
email are not attributed to you.
[Troubleshooting](/troubleshooting/#empty-activity-or-commit-heatmap)
covers the fix.

[Notifications and email](/guides/notifications/) explains which of
these actions notify the other person.
