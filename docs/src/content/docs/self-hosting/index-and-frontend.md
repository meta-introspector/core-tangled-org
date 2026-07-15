---
title: Running your own index and frontend
description:
  Run hydrant, bobbin, gitmirror, and the web app to get your own view
  of the network, or a fully private Tangled.
---

The read side of Tangled is four services: **hydrant** collects records,
**bobbin** serves the read API, **gitmirror** mirrors git data, and
**web** is the frontend. Running them gives you your own index of the
public network, or, pointed at your own PDS, PLC, and knots, a fully
independent Tangled network.

With these, you run all of Tangled yourself. If you only need a knot or
spindle, keep using the index and frontend we run instead. Because
Tangled is [federated](/architecture/federation/), your own frontend
also works with knots and spindles run by anyone else.

`docker-compose.yml` in the repository is a complete, working private
network (PDS, PLC, knot, spindle, hydrant, bobbin, gitmirror, web,
deliberi, migrator) and the best reference for wiring. Its images are
for development: they set dev flags and disable signature checks, so
don't copy them to production unchanged.

## What to run

| Service             | Needs                                       | Talks to                                       |
| ------------------- | ------------------------------------------- | ---------------------------------------------- |
| Hydrant             | Persistent volume (`HYDRANT_DATABASE_PATH`) | Relays, PDS and knot firehoses, PLC            |
| Bobbin              | Memory; no disk                             | Hydrant `/stream`, gitmirror                   |
| Gitmirror           | Postgres, disk for mirrors                  | Hydrant `/stream`, every knot                  |
| Web                 | Node 22+                                    | Bobbin, PDSes, knots, spindles                 |
| Deliberi (optional) | SQLite                                      | Hydrant `/subscribe`, bobbin, Resend for email |
| Zoekt (optional)    | Disk for the index                          | Bobbin forwards code search                    |

None of these has a NixOS module yet except gitmirror, whose
`services.tangled.knotmirror` module also runs the Go knotmirror. Use
the Containerfiles in `bobbin/containerfiles/` and `web/Containerfile`.

## Wiring

Start in dependency order: hydrant, then gitmirror and bobbin, then web.

```sh
# hydrant
HYDRANT_RELAY_HOSTS=pds::wss://pds.example.com,pds::wss://knot.example.com
HYDRANT_CRAWLER_URLS=list_repos::https://pds.example.com,list_repos::https://knot.example.com
HYDRANT_PLC_URL=https://plc.example.com
HYDRANT_FILTER_COLLECTIONS=org.tangled.*
HYDRANT_FILTER_SIGNALS=org.tangled.actor.profile,org.tangled.repo.manifest,org.tangled.repo.declaration,org.tangled.git.refs
HYDRANT_BACKFILL_STRATEGY=sparse-filter

# gitmirror
GITMIRROR_HYDRANT_URL=ws://hydrant:3000
GITMIRROR_DATABASE_URL=postgres://gitmirror@postgres/gitmirror
GITMIRROR_SCAN_PATH=/var/lib/gitmirror
GITMIRROR_SERVICE_DID=did:web:mirror.example.com

# bobbin
BOBBIN_HYDRANT_URL=http://hydrant:3000
BOBBIN_SLINGSHOT_URL=http://hydrant:3000
BOBBIN_SERVICE_DID=did:web:api.example.com
BOBBIN_MIRROR_URL=http://gitmirror:9001

# web
BOBBIN_URL=https://api.example.com
PRIMARY_KNOT=knot.example.com
PRIMARY_SPINDLE=spindle.example.com
```

Build the web image with your origin baked in (`VITE_OAUTH_CLIENT_ID`,
`VITE_OAUTH_REDIRECT_URI`, and for a private PLC,
`VITE_HANDLE_RESOLVER_URL` and `VITE_PLC_DIRECTORY_URL`);
[Web](/components/other-services/#web) shows the command. For the public
network, relay hosts and crawlers point at the public relays instead of
your own PDS.

Service-auth tokens name each service by `did:web:<host>`, so every
`*_SERVICE_DID` must match the hostname clients use for it. Bobbin,
knots, and spindles must allow CORS from the web origin.

## Startup and failure behavior

Bobbin has no database: every start replays hydrant from cursor 0, and
until it catches up `/_ready` returns 503 and listings are incomplete.
On a large network that replay takes a while, so plan restarts. Hydrant
and gitmirror keep state and resume. If gitmirror is down, code browsing
and merges fail but issues, pulls, and profiles still load. If hydrant
is down, nothing new appears, and bobbin can't start.

To have a spindle or deliberi follow your network, point
`SPINDLE_SERVER_JETSTREAM_ENDPOINT` and `DELIBERI_JETSTREAM_ENDPOINT` at
hydrant's `wss://<hydrant>/subscribe`.

[Hydrant and Bobbin](/components/bobbin/),
[Gitmirror](/components/gitmirror/), and
[Web](/components/other-services/#web) list every setting.
[Network and Security](/self-hosting/network/) covers proxies and CORS.
