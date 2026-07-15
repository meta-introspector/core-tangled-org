---
title: Account settings
description:
  Edit your profile, manage SSH keys and emails, set notification
  preferences, save knots and spindles, and use several accounts.
---

Account settings live at `/settings`. Your profile and SSH keys are
saved to your account provider (your PDS); emails, notification
preferences, and saved knots and spindles are stored by us.

| Tab             | What it changes                          |
| --------------- | ---------------------------------------- |
| Profile         | Bio, pronouns, location, links, avatar   |
| SSH Keys        | Keys used to push and sign               |
| Emails          | Addresses, verification, primary         |
| Notifications   | Event toggles, email digests             |
| Knots, Spindles | Hosts offered when creating a repository |
| Organizations   | Organizations you control                |

## Profile

Edit your bio, pronouns, location, and up to five links, and upload an
avatar. The tab also shows your handle, DID, and PDS. The **Organization
layout** toggle marks the account as an organization; see
[Organizations](/guides/organizations/).

## SSH keys

Select **Add key**, give it a title, and paste a public key such as the
contents of `~/.ssh/id_ed25519.pub`. Knots use these keys to decide who
is pushing: a push is accepted only from a key published by an account
allowed to push to that repository. Knots remember keys for about an
hour, so a removed key can keep working for that long. The same key can
sign commits, see [Signing commits](/guides/signing-commits/).

## Emails

Add an address and Tangled sends a verification link; the address shows
**Verified** once you open it. You can resend the link, remove an
address, or choose the **Primary** one. Verified emails link your
commits to your account, and the verified primary address receives
notification digests.

## Notifications

One toggle per event and an **Email notifications** switch.
[Notifications and email](/guides/notifications/) explains what each
does.

## Knots and spindles

These tabs list your own knots and spindles, offered next to Tangled's
when you create a repository or set up CI. Adding one here doesn't give
you access to it; a knot only accepts repositories from its members.

A knot operator can send you an invite link of the form
`/invite?knot=<host>&code=<code>`. Opening it while signed in shows
**Join &lt;host&gt;**: Tangled redeems the code, which makes you a
member of the knot, and saves the knot to your list. An invalid code or
host shows "Invalid invite link".

## Several accounts

Sign in with any atproto handle; your PDS is found from the handle. Use
**Add account** in the account menu to sign in with another one, and
**Switch account** to change which one you act as. When Tangled needs a
permission your session doesn't have yet (webhooks, invites, reports),
it asks you to sign in again rather than failing.

[Troubleshooting](/troubleshooting/) covers sign-in and push problems.
