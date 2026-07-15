---
title: Organizations
description:
  Create an organization account, invite members, act as the
  organization, and leave it.
---

An organization on Tangled is a real atproto account with its own DID
and handle. Members are accounts that have been granted control of it.

```text
acme.tngl.sh   controlled by alice.tngl.sh (owner), bob.bsky.social (member)
```

## Creating an organization

1. Verify an email address under **Settings → Emails**. Creation is
   refused without one.
2. Open `/organizations/new` and choose a name: 4–63 characters,
   lowercase letters, digits, and hyphens, not starting or ending with a
   hyphen.
3. Tangled creates the account `<name>.<org-domain>` with you as its
   controller and marks it as an organization.

You may be asked to sign in again so Tangled can request permission to
create the account. If the name is already taken, creation fails and
nothing is created. If the account is created but setting up its profile
fails, you get a warning; the organization exists and you can finish
setup from its welcome page.

Each person can create a limited number of organizations. Hitting the
cap shows "You have reached the limit on organizations you can create."

## Members and roles

The creator is the **owner** and can manage the account. Invited people
are **members**: open the organization's profile, go to **Settings →
Members**, and add accounts. Members can act as the organization but
can't manage the account. Owners can remove members from the same tab.

## Acting as the organization

Members don't sign in to the organization with a password; Tangled lets
you act as it through your own account when you create a repository,
edit the organization's profile, or manage members. On the
new-repository page, pick the organization in the owner selector; the
repository then belongs to the organization and appears as
`/<org-handle>/<repo>`.

What you do as the organization is attributed to the organization, not
to you.

## Leaving

**Settings → Organizations** lists the organizations you control. Select
**Leave** to give up your access. You lose access to the organization's
repositories and settings immediately, and an owner has to invite you
back.

[Identity and repository DIDs](/architecture/identity/) explains
accounts and DIDs.
