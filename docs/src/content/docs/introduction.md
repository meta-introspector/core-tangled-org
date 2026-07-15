---
title: What is Tangled
description:
  Tangled is a git forge built on the AT Protocol that you can use
  hosted, or self-host in part or in full.
---

Tangled is a social code forge: you can host git repositories,
collaborate on issues and pull requests, follow other devs and star
their repos. However, Tangled is different from the rest: every part of
Tangled is open source: you can self-host a single piece, like the
server that stores your code, or all of it.

It's also built to be hacked on. The pieces talk to each other through
public interfaces, so you can replace any of them with your own: people
have written a knot that keeps repositories on code.storage, and a
spindle that runs CI on Buildkite.
[Federation and hackability](/architecture/federation/) shows how.

You don't need to run anything to use Tangled. Sign in, create a
repository, and push. [Quick start](/quick-start/) walks through it.

## How it is split

Your account lives with an **account provider** (a PDS, or Personal Data
Server), the same kind of account you might already use for Bluesky. It
holds your profile, follows, stars, SSH public keys, and a small entry
for each repository you own. Git data lives on a **knot**, a git server.
Each repository has its own identity (a DID), and its issues, pull
requests, comments, reactions and labels are stored next to the code on
the knot, not in your account.

**Spindles** run CI: they run the workflows in `.tangled/workflows/`
when you push. The web app saves your changes to your account or to the
knot, and shows everything gathered from across the network. No web app
holds a privileged copy of your data: it all comes from accounts and
knots. The [architecture overview](/architecture/overview/) shows how
the pieces connect.

## Hosted and self-hosted

You can host with Tangled, or self-host. Tangled is federated: knots,
spindles, accounts and web apps run by different people work together,
so you can run all of it, some of it, or none of it. See
[Federation](/architecture/federation/).

| Piece             | What we run                                     | You can run your own                                                              |
| ----------------- | ----------------------------------------------- | --------------------------------------------------------------------------------- |
| Account (PDS)     | Signup gives you a `<name>.tngl.sh` account     | Yes, any atproto PDS works                                                        |
| Knot              | Shared knots, the default is `knot1.tangled.sh` | Yes, see [Self-hosting a knot](/knots/self-hosting/)                              |
| Spindle           | `spindle.tangled.sh`                            | Yes, see [Self-hosting a spindle](/spindles/self-hosting/)                        |
| Web app and index | The website at `tangled.org`                    | Yes, see [Running your own index and frontend](/self-hosting/index-and-frontend/) |

The usual reason to self-host is a knot: your code then lives on a
machine you control, while the web app still shows it and accepts issues
and pull requests against it. A self-hosted spindle lets you run CI on
your own hardware. Run every piece yourself and you have a fully
independent Tangled. [Choosing what to run](/self-hosting/) compares the
options.

[Coming from GitHub](/coming-from-github/) maps familiar concepts onto
Tangled, and [Why AT Protocol](/why-atproto/) explains the design
choice.
