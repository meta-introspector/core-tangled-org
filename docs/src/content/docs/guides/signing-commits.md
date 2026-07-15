---
title: Signing commits
description:
  Sign commits with SSH or GPG, and how Tangled ties commit emails to
  your account.
---

Git stores a commit signature inside the commit object, so a signed
commit stays signed wherever it is copied. Tangled also links each
commit's author to an account by its email address. These are two
separate things: signing proves who made the commit, the email decides
whose profile it shows on.

```sh
git config --global gpg.format ssh
git config --global user.signingkey ~/.ssh/id_ed25519.pub
git config --global commit.gpgsign true
```

## Signing with SSH

The commands above make Git sign every commit with your SSH key. The key
can be the same one you push with; add its public half under **Settings
→ SSH Keys** so it is published with your account, where anyone can
fetch it to check your signatures.

With Jujutsu, add this to your config:

```toml
[signing]
behavior = "own"
backend = "ssh"
key = "~/.ssh/id_ed25519.pub"
```

GPG signing works as in any Git setup (`gpg.format openpgp`,
`user.signingkey <key-id>`). Tangled stores the signature unchanged.

## Linking commits to your account

Tangled maps a commit to your account when its author email is either:

- one of your **verified** emails (add them under **Settings → Emails**
  and open the link sent to each), or
- your DID itself, for example `git config user.email did:plc:abcd1234`.

Linked commits count toward your profile heatmap, and their authors are
linked on the repository page, in blame, and in `Signed-off-by:`
trailers. Only verified emails count, so nobody can claim your commits
by adding your address to their account. If email verification is
temporarily unavailable, only commits that use your DID as the email are
counted.

Commits with an unverified or unknown email still exist and display
normally; they just aren't linked to anyone.

[Account settings](/guides/account/) covers keys and emails.
[Troubleshooting](/troubleshooting/#commits-not-linked-to-your-account)
has the checklist.
