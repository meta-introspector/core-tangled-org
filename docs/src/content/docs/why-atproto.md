---
title: Why AT Protocol
description:
  Why Tangled is built on the AT Protocol, and what that gives you over
  centralized, federated, or peer-to-peer forges.
---

Tangled is built on the [AT Protocol](https://atproto.com) so that your
identity, your social graph and your projects don't belong to any one
server, including Tangled's. This page explains the reasoning. You don't
need any of it to use Tangled.

## The problem

Code collaboration has one of the strongest network effects in software.
Issues, pull requests, reviews, stars and followers all live wherever
the code lives. On a centralized forge that is one company's database,
and leaving means starting over: new identity, new social graph, and
years of discussion left behind.

Decentralized forges each solve part of this:

- **Federation** (ActivityPub, as in Forgejo) spreads hosting across
  instances, but your identity is bound to your instance. If it shuts
  down or defederates, your account goes with it, and collaboration
  across instances is only as good as the bridges between them.
- **Peer-to-peer** (as in Radicle) gives you full sovereignty, but
  pushes key management, discovery and availability onto every user.

The AT Protocol sits between the two: data is spread across servers
anyone can run, while identity is global and portable.

## Identity that outlives servers

Your identity is a [DID](https://atproto.com/specs/did), a stable
identifier independent of any server, fronted by a handle that is
usually a domain name. Your account lives on a PDS of your choosing, and
you can move to another PDS without changing who you are. Everything on
Tangled refers to your DID, so your repositories, issues and followers
survive the move.

It is also one account for the whole network. The account you use for
Bluesky or any other atproto application signs you into Tangled, so the
people you collaborate with may already be here.

Tangled applies the same idea to repositories. Each repository has its
own DID, so it keeps one identity when it is renamed, and other records
point at that DID rather than at a path on a server.
[Identity and repository DIDs](/architecture/identity/) has the details.

## Data as signed records

Everything social on Tangled is a signed, public atproto record, not a
row in a private database. Your profile, follows, stars and SSH keys are
stored in your own account. A project's issues, pull requests, comments
and labels are stored with the repository on its knot, with the author
of each one recorded inside it. Git data stays in git on the knot.

This has practical consequences:

- **Anyone can build on it.** Every record is public. Any web app is one
  view of the network, and anyone can run another.
  [How data moves](/architecture/data-flow/) follows a change from
  saving it to seeing it on a page.
- **No privileged write path.** The web app saves your changes to your
  account or to a knot the same way any other app would.
- **Hosting is a choice.** Tangled is
  [federated](/architecture/federation/): use the PDS and knots we run,
  run your own, or mix the two. Services run by different people still
  work together.

## Services that don't share secrets

Tangled is a set of small, independently hosted services. Knots host
git, [spindles](/spindles/) run CI, and the website ties them together.
When one service acts for you on another, your account provider signs a
short-lived permission for that one action, and the receiving service
checks it against your public identity. No API tokens or shared secrets
are set up between services: a knot trusts a request from you the same
way whichever website sent it.

## The tenets

1. **Ownership of data.** Your identity and social data are yours,
   portable across servers and applications.
2. **Low barrier to entry.** Sign up in seconds on
   [tangled.org](https://tangled.org/signup), or bring an existing
   atproto account. Self-hosting is optional, never required: run all of
   it, some of it, or none of it.
3. **No compromise on experience.** One frontend gives the whole
   decentralized network the coherence of a single site.

## Further reading

- [Introducing Tangled](https://blog.tangled.org/intro), the
  announcement post.
- [What is Tangled](/introduction/) and the
  [architecture overview](/architecture/overview/).
- [AT Protocol documentation](https://atproto.com/docs).
