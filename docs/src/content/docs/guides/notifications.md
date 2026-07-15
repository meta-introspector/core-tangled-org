---
title: Notifications and email
description:
  What triggers a notification, how subscriptions decide who receives
  it, and how to set preferences and email digests.
---

Open `/notifications` to read your notifications; the bell in the header
shows the unread count. It can take a few seconds for a new notification
to appear after the event that caused it.

## What notifies you

| Event                                               | Who is notified                                 |
| --------------------------------------------------- | ----------------------------------------------- |
| Someone stars your repository                       | The repository owner                            |
| Someone follows you                                 | The followed account                            |
| A new issue or pull request                         | Subscribers of the repository                   |
| A comment on an issue or pull request               | Subscribers of the thread and of the repository |
| An `@mention` in an issue, pull request, or comment | The mentioned account                           |
| You're invited as a collaborator                    | The invited account                             |

You never get notified about your own actions. A mention takes priority:
if you are both mentioned and subscribed, you get a single "mentioned
you" entry.

Only **new** things notify. Editing an issue or comment, closing or
reopening an issue, and merging a pull request do not produce
notifications.

## Subscriptions

A subscription is saved to your account and points either at a
repository or at a single issue or pull request. Everyone subscribed to
the repository or thread is notified.

- **Watch** on a repository page subscribes you to the whole repository:
  new issues, new pull requests, and every comment.
- **Subscribe** on an issue or pull request subscribes you to that
  thread.
- Opening an issue or pull request, or commenting on one, subscribes you
  to that thread automatically.

Owning a repository does not subscribe you to it. Select **Watch** on
your own repositories if you want to hear about new issues and pull
requests.

## The inbox

The inbox splits entries into **work** (issues, pull requests, comments,
mentions, invites) and **social** (stars, follows). You can filter to
unread, mark one entry read, mark a whole thread read, or mark
everything read. Marking an entry read changes only the inbox.

## Preferences

**Settings → Notifications** has one toggle per event type, plus **Email
notifications**. Every event type is on by default and email is off.
Preferences apply to future notifications only; turning one off doesn't
remove existing entries.

## Email digests

With **Email notifications** on, Tangled batches unread work
notifications (new issues and pull requests, comments, mentions) into a
digest email. It waits about ten minutes after an event before sending,
so bursts of activity arrive as one message. Stars, follows, and invites
stay in the web inbox.

Digests go only to your **verified primary** email. Add and verify one
under **Settings → Emails** first: Tangled sends a verification link,
and the address shows as verified once you open it. Without a verified
primary address, no email is sent.

[Account settings](/guides/account/) covers emails.
