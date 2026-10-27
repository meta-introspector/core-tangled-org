---
title: Run a frontend
description:
  Run the Tangled web app against your own index, under your own
  origin.
---

**Web** is Tangled's frontend: the website at `tangled.org`. It reads
from an index's bobbin, and talks to PDSes, knots, and spindles directly
on behalf of the signed-in user. [Run an index](/docs/self-hosting/indexer/)
covers running the bobbin it reads from.

Because Tangled is [federated](/docs/architecture/federation/), your own
frontend also works with knots and spindles run by anyone else.

## What to run

| Service | Needs    | Talks to                       |
| ------- | -------- | ------------------------------ |
| Web     | Node 22+ | Bobbin, PDSes, knots, spindles |

Web has no NixOS module yet. Use `web/Containerfile`, which builds a
Node server; a Cloudflare Workers adapter is also available.

## Wiring

Start web once the index it reads from is up.

```sh
BOBBIN_URL=https://api.example.com
PRIMARY_KNOT=knot.example.com
PRIMARY_SPINDLE=spindle.example.com
```

Build the web image with your origin baked in (`VITE_OAUTH_CLIENT_ID`,
`VITE_OAUTH_REDIRECT_URI`, and for a private PLC,
`VITE_HANDLE_RESOLVER_URL` and `VITE_PLC_DIRECTORY_URL`);
[Web](/docs/components/other-services/#web) shows the command.

Bobbin, knots, and spindles must allow CORS from the web origin.
[Network and Security](/docs/self-hosting/network/) covers proxies and CORS.
