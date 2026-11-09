---
slug: we-rewrote-our-git-server
title: We rewrote our git server
date: 2026-11-09
announce: true
authors:
  - name: Lewis
    email: lewis@tangled.org
    handle: oyster.cafe
---

What would you do with your project, if you had a blank slate? This question
seems to tantalize many software engineers; the gift of hindsight working its
magic. There's a tale as old as epoch regarding the perils and pitfalls of
actually _doing_ a rewrite from scratch, but one still hears about successful
cases every now and then. The following is why and how Tangled was able to
rewrite its knot server from scratch.

## Tangled's old knot architecture

At Tangled, git data is stored on a knot server. The TL;DR of how a knot
operated pre-rewrite is that it stored git repositories using the disk as its
state, while metadata was separately stored in a SQLite DB (such as authority on
the members/collaborators allowed to access the knot). Also, knots were written
such that they shelled out to git, and required an OpenSSH-or-equivalent SSH
server separately to be git-push-able over the internet. These are natural
fronds of a project grown as needed, trying to come to life with the question of
whether this architecture makes sense & do people want such a federated VCS
platform, rather than how we can make this knot a beautiful pearl that sparks
joy. If Tangled had focused on the latter the first time around, Tangled would
probably still be in its drawing-board phase.

The SQLite DB, git-shelling, and separate SSH could barely be called issues, and
we considered simply updating the knots at the time rather than rewriting from
scratch, however in order to fix them without an entire rewrite, we'd have to
continue relying on what the Golang ecosystem could provide: for example, if we
were to inline the git operations using
[go-git](https://github.com/go-git/go-git) we'd be limiting ourselves to having
knots that only either understand SHA1 or SHA256 and not both.

Tangled avoided the dreaded sticky
perpetually-half-born-rewrite-while-operations-continue-on-the-parent problem
because Tangled initially didn't sanction a rewrite ahead of time at all! Due to
Tangled's hackable nature, I Lewis was able and willing to make a rewrite of a
knot completely from scratch _in my spare time_, to my liking, as a labor of
love. At first, it was a proof of concept, and then after it continued to
operate (and quack) like any other knot, Tangled asked me if the company could
inline it into the monorepo. I never said this would be usable advice for anyone
else to enact their own rewrites, heh.

## COBs recap

Collaborative Objects (COBs) are something of a methodology (seemingly) invented
by [Omar Jarjur & others at Google](https://github.com/google/git-appraise) with
the term "COB" itself coined by [Radicle](https://radicle.xyz).

> Actually, due to the way that one interacts with Tangled repos, we'd rather
> call COBs "Contributive Objects" instead of "collaborative".

The gist is using git storage itself as a database to achieve collectively-owned
(meta)data. The reasoning to use git itself is that it _is_ a database after all
([rather than being a compiler](https://x.com/PredragGruevski/status/1460665729083187202)),
so we can cut down on unnecessary splitting of authoritative state into separate
stores. In the case of the pre-rewrite knot, it was technically possible to
somehow get into a situation where the left-hemisphere of the SQLite DB could be
gone/broken while the git repos on disk work fine, or vice-versa. What good is
one without the other?

Thank you Radicle for the COB idea! Ours are structured decently differently
from theirs such that we couldn't _literally_ use their public crate for COBs,
but the idea is directly 1 to 1. We knew that we'd need to store more social
data on knots down the road (for what has now been released as Tangled v1.20.0
and beyond) so the groundwork for that eventuality was laid out in the form of
arbitrary COBs that only happened to specifically be for storing collaborators
and members when our rewrite of the knot server was initially at feature-parity
with the old knot code.

Something fun about our arbitrary COBs on knots is that they're shaped in such a
way as to most easily store "records" a la atproto, so that we could focus more
on making a knot act more like an atproto PDS! A PDS is also a kind of database,
its record storage being a kind of NoSQL KV, along with blob storage. One of
many advantages of storing atproto records in _version control_ is that we are
able to hold a superset of a given atproto record: we can store its history
along with its current state, for provenance purposes. As for dealing with blob
storage on a knot, if only there was somewhere on our server that needs to store
large files that might otherwise bog down regular operation of records and git
history.. oh right, the Large File Storage! (That will in all likelihood become
Large Object Promisor storage too.)

## What Tangled prioritizes in system architecture

The consolidation of state in knots into one place has many future benefits,
that suit Tangled's (and your) needs. One may think that getting rid of a SQLite
DB is gratuitous and unnecessary showing off, but we actually love SQLite!
Consider this: a knot can still in theory use SQLite _for all its state_ just
fine. Or Postgres. Or object storage. When that state is conceptually in one
place, it makes it very easy to extend & build on top of knots without having to
build from scratch oneself. To this end, we'll also be moulding the knot
internals to componentize the operation of git itself, if someone wants a knot
that only speaks Mercurial or whatever future backend JJ might dream up, for
example.

> Having removed SQLite as left-hemisphere, I do miss being able to debug by
> simply SQL querying ACL data rather than having to recurse the `refs/` dir.

Tangled's priority is to make end-user-runnable software that sparks joy. I say
this because there are plenty of architectures for a knot that we could've
rewritten to that satisfies mass-scale or throughput first, (and not saying we
_won't_ make variations or even builtins that support those) but prio number one
is something that people will want to run at home for fun and peace of mind. To
that effect, our knot implementation post-rewrite maintains its state all in one
place as mentioned, as well as all git and SSH operations within the binary
itself, using [gix](https://github.com/GitoxideLabs/gitoxide) and
[russh](https://github.com/Eugeny/russh) respectively at time of writing.
