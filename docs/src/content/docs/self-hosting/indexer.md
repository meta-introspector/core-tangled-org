---
title: Run an index
description:
  Run hydrant, bobbin, and knotmirror to get your own index of the
  network, or of a fully private Tangled.
---

The index is three services: **hydrant** collects records, **bobbin**
serves the read API, and **knotmirror** mirrors git data. Running them
gives you your own index of the public network, or, pointed at your own
PDS, PLC, and knots, a fully independent Tangled network. A
[frontend](/docs/self-hosting/frontend/) reads from it.

If you only need a knot or spindle, keep using the index we run instead.
Because Tangled is [federated](/docs/architecture/federation/), your own index
also works with knots and spindles run by anyone else.

`localinfra/pc` in the repository is a complete, working private
network (PDS, PLC, knot, spindle, hydrant, bobbin, knotmirror, web,
deliberi, migrator) and the best reference for wiring: each service's
environment is in `localinfra/pc/services/<name>/run`. It is for
development: it sets dev flags and disables signature checks, so don't
copy it to production unchanged.

## What to run

| Service             | Needs                                       | Talks to                                       |
| ------------------- | ------------------------------------------- | ---------------------------------------------- |
| Hydrant             | Persistent volume (`HYDRANT_DATABASE_PATH`) | Relays, PDS and knot firehoses, PLC            |
| Bobbin              | Memory; no disk                             | Hydrant `/stream`, knotmirror                  |
| Knotmirror          | Postgres, disk for mirrors                  | Hydrant `/stream`, every knot                  |
| Deliberi (optional) | SQLite                                      | Hydrant `/subscribe`, bobbin, Resend for email |
| Zoekt (optional)    | Disk for the index                          | Bobbin forwards code search                    |

None of these has a NixOS module yet except knotmirror, whose
`services.tangled.knotmirror` module can also run the legacy Go knotmirror. Use
the Containerfiles in `bobbin/containerfiles/`.

## Wiring

Start in dependency order: hydrant, then knotmirror and bobbin.

```sh
# hydrant
HYDRANT_RELAY_HOSTS=pds::wss://pds.example.com,pds::wss://knot.example.com
HYDRANT_CRAWLER_URLS=list_repos::https://pds.example.com,list_repos::https://knot.example.com
HYDRANT_PLC_URL=https://plc.example.com
HYDRANT_FILTER_COLLECTIONS=org.tangled.*
HYDRANT_FILTER_SIGNALS=org.tangled.actor.profile,org.tangled.repo.manifest,org.tangled.repo.declaration,org.tangled.git.refs
HYDRANT_BACKFILL_STRATEGY=sparse-filter

# knotmirror
KNOTMIRROR_HYDRANT_URL=ws://hydrant:3000
KNOTMIRROR_DATABASE_URL=postgres://knotmirror@postgres/knotmirror
KNOTMIRROR_SCAN_PATH=/var/lib/knotmirror
KNOTMIRROR_SERVICE_DID=did:web:mirror.example.com

# bobbin
BOBBIN_HYDRANT_URL=http://hydrant:3000
BOBBIN_SLINGSHOT_URL=http://hydrant:3000
BOBBIN_SERVICE_DID=did:web:api.example.com
BOBBIN_MIRROR_URL=http://knotmirror:9001
```

For the public network, relay hosts and crawlers point at the public
relays instead of your own PDS.

Service-auth tokens name each service by `did:web:<host>`, so every
`*_SERVICE_DID` must match the hostname clients use for it. Bobbin must
allow CORS from the web origin.

## Startup and failure behavior

Bobbin has no database: every start replays hydrant from cursor 0, and
until it catches up `/_ready` returns 503 and listings are incomplete.
On a large network that replay takes a while, so plan restarts. Hydrant
and knotmirror keep state and resume. If knotmirror is down, code browsing
and merges fail but issues, pulls, and profiles still load. If hydrant
is down, nothing new appears, and bobbin can't start.

To have a spindle or deliberi follow your network, point
`SPINDLE_SERVER_JETSTREAM_ENDPOINT` and `DELIBERI_JETSTREAM_ENDPOINT` at
hydrant's `wss://<hydrant>/subscribe`.

[Hydrant and Bobbin](/docs/components/bobbin/) and
[Knotmirror](/docs/components/knotmirror/) list every setting.
[Network and Security](/docs/self-hosting/network/) covers proxies and CORS.
