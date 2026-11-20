---
atroot: true
template:
slug: namespace-engine
rkey: 3n2qruwj5du22
title: Run CI in your Namespace workspace
subtitle: A Discord bot, new themes and more
image: https://assets.tangled.network/blog/newsletter/04/namespace.svg
ogImage: https://assets.tangled.network/blog/newsletter/04/namespace.png
date: 2026-11-20
draft: true
authors:
  - name: Anirudh
    email: anirudh@tangled.org
    handle: anirudh.fi
---

Spindles have a new engine, `namespace`. It runs workflows on machines
in your own [Namespace](https://namespace.so) workspace.

```yaml
engine: namespace
namespace:
  workspace: tenant_abc123
  machine: linux/arm64:8x16
  cache:
    nix: true
dependencies: [go]
steps:
  - name: test
    command: go test ./...
```

Spindle doesn't store any Namespace credentials. Instead, each run gets a
short-lived [OIDC token][oidc] from the spindle and exchanges it for access to your
workspace. To allow this, the workspace owner runs `nsc auth
trust-relationships add` once per repository; see [Trusting the
spindle][trust]. Self-hosted spindles need OIDC turned on first: [OIDC
federation for operators][oidc-ops].

[oidc]: https://tangled.org/docs/spindles/oidc/
[trust]: https://tangled.org/docs/spindles/engines/#trusting-the-spindle
[oidc-ops]: https://tangled.org/docs/spindles/oidc/#for-operators

On Linux, steps run in a container from the workflow's `image`, and
`dependencies` are installed with Nix. On amd64 machines the container
also gets `/dev/kvm`, so steps can start virtual machines. On macOS,
steps run directly on the machine, which comes with Xcode. Choose the
macOS version with `selectors`, for example `macos.version=27.x`.

Caches use [Namespace cache
volumes](https://namespace.so/docs/architecture/storage/cache-volumes) in your
workspace.
`namespace.cache.nix` keeps `/nix` between runs,
`namespace.cache.images` keeps the images Linux runs pull, and the
`cache` field keeps any directories you list. See
[Caching](https://tangled.org/docs/spindles/engines/#caching) for how
volumes are kept and when a run misses them.

This release also lets one file hold several workflows, under a
top-level `workflows` key; see [Several workflows in one
file](https://tangled.org/docs/spindles/workflows/#several-workflows-in-one-file).
The [engine
documentation](https://tangled.org/docs/spindles/engines/#namespace-engine)
covers every field.

## A Discord bot

Tangled now has a Discord bot. It posts a repository's new issues, pull
requests, tags, artifacts and star milestones to a channel, for any
public repository. [Add it to your
server](https://discord-bot.tangled.org/invite), then run
`/tangled watch repo:tangled.org/core` in the channel you want.

You can turn off individual events, post to another channel, or watch
any record collection in a repository. See the [Discord bot
docs](https://tangled.org/docs/integrations/discord/) for every command,
and [building an
integration](https://tangled.org/docs/integrations/contributing/) if you
want to make your own.

## All sorts of knots and spindles

A knot is just a git server that satisfies [an XRPC
surface](https://tangled.org/docs/api/knot/), and people have been building
their own:

- [**yumak**](https://tangled.org/ptr.pet/yumak): a knot with no daemon. It
  turns repos and records into static files nginx serves from disk.
- [**naut**](https://tangled.org/oppi.li/naut): a knot that runs as a single
  Cloudflare Worker, with each repo stored in Cloudflare Artifacts.
- [**exe-knot**](https://tangled.org/anirudh.fi/exe-knot): the standard knot on
  an [exe.dev](https://exe.dev) VM, with a reusable setup prompt to run your
  own.
- [**walknot**](https://tangled.org/futo.tech/walknot): knot2 with its storage
  in an S3 bucket, so you can run one replica or many on Kubernetes and lose
  any of their disks without losing data.

A spindle only has to read workflows and report back, so it can drive other CI
systems:

- [**spindle-crowci**](https://tangled.org/boltless.me/spindle-crowci): runs
  Tangled pipelines on [Crow CI](https://crowci.com) agents, or on stock Gitea
  runners for GitHub Actions workflows.
- [**avsm's OxCaml
  spindle**](https://anil.recoil.org/notes/2026w45#a-custom-tangled-spindle-for-auto-ci):
  detects a repository's languages and toolchains, so it gets CI without a
  workflow file, and hands the jobs to the existing
  [OCluster](https://github.com/ocurrent/ocluster) runners from the OCurrent
  project.

## Themes and activity

<figure class="my-6">
  <svg viewBox="0 0 720 196" xmlns="http://www.w3.org/2000/svg" role="img" aria-label="The six theme presets: Default Light, Default Dark, Classic Light, Classic Dark, Snow and Ash" class="w-full h-auto" font-family="ui-sans-serif, system-ui, sans-serif">
    <g transform="translate(0 0)">
      <rect x="0.5" y="0.5" width="227" height="88" rx="10" fill="#ffffff" stroke="#00000022"/>
      <rect x="16" y="18" width="110" height="9" rx="4.5" fill="#0a0a0a"/>
      <rect x="16" y="36" width="160" height="7" rx="3.5" fill="#0a0a0a" opacity=".35"/>
      <rect x="16" y="50" width="130" height="7" rx="3.5" fill="#0a0a0a" opacity=".35"/>
      <rect x="160" y="60" width="52" height="18" rx="5" fill="#5750f1"/>
      <text x="16" y="78" font-size="11" fill="#0a0a0a">Default Light</text>
    </g>
    <g transform="translate(246 0)">
      <rect x="0.5" y="0.5" width="227" height="88" rx="10" fill="#141414" stroke="#ffffff22"/>
      <rect x="16" y="18" width="110" height="9" rx="4.5" fill="#fafafa"/>
      <rect x="16" y="36" width="160" height="7" rx="3.5" fill="#fafafa" opacity=".35"/>
      <rect x="16" y="50" width="130" height="7" rx="3.5" fill="#fafafa" opacity=".35"/>
      <rect x="160" y="60" width="52" height="18" rx="5" fill="#6a63f0"/>
      <text x="16" y="78" font-size="11" fill="#fafafa">Default Dark</text>
    </g>
    <g transform="translate(492 0)">
      <rect x="0.5" y="0.5" width="227" height="88" rx="10" fill="#ffffff" stroke="#00000022"/>
      <rect x="16" y="18" width="110" height="9" rx="4.5" fill="#111827"/>
      <rect x="16" y="36" width="160" height="7" rx="3.5" fill="#111827" opacity=".35"/>
      <rect x="16" y="50" width="130" height="7" rx="3.5" fill="#111827" opacity=".35"/>
      <rect x="160" y="60" width="52" height="18" rx="5" fill="#5750f1"/>
      <text x="16" y="78" font-size="11" fill="#111827">Classic Light</text>
    </g>
    <g transform="translate(0 106)">
      <rect x="0.5" y="0.5" width="227" height="88" rx="10" fill="#1f2937" stroke="#ffffff22"/>
      <rect x="16" y="18" width="110" height="9" rx="4.5" fill="#f3f4f6"/>
      <rect x="16" y="36" width="160" height="7" rx="3.5" fill="#f3f4f6" opacity=".35"/>
      <rect x="16" y="50" width="130" height="7" rx="3.5" fill="#f3f4f6" opacity=".35"/>
      <rect x="160" y="60" width="52" height="18" rx="5" fill="#6a63f0"/>
      <text x="16" y="78" font-size="11" fill="#f3f4f6">Classic Dark</text>
    </g>
    <g transform="translate(246 106)">
      <rect x="0.5" y="0.5" width="227" height="88" rx="10" fill="#ffffff" stroke="#00000022"/>
      <rect x="16" y="18" width="110" height="9" rx="4.5" fill="#282a30"/>
      <rect x="16" y="36" width="160" height="7" rx="3.5" fill="#282a30" opacity=".35"/>
      <rect x="16" y="50" width="130" height="7" rx="3.5" fill="#282a30" opacity=".35"/>
      <rect x="160" y="60" width="52" height="18" rx="5" fill="#5e6ad2"/>
      <text x="16" y="78" font-size="11" fill="#282a30">Snow</text>
    </g>
    <g transform="translate(492 106)">
      <rect x="0.5" y="0.5" width="227" height="88" rx="10" fill="#313338" stroke="#ffffff22"/>
      <rect x="16" y="18" width="110" height="9" rx="4.5" fill="#eceef0"/>
      <rect x="16" y="36" width="160" height="7" rx="3.5" fill="#eceef0" opacity=".35"/>
      <rect x="16" y="50" width="130" height="7" rx="3.5" fill="#eceef0" opacity=".35"/>
      <rect x="160" y="60" width="52" height="18" rx="5" fill="#5865f2"/>
      <text x="16" y="78" font-size="11" fill="#eceef0">Ash</text>
    </g>
  </svg>
  <figcaption class="text-sm opacity-70 text-center">The six theme presets</figcaption>
</figure>

Tangled now has six theme presets. Due to popular demand, we decided to bring
back the Classic Light and Dark themes, along with two new ones: Snow and Ash.

The profile activity graph has seen some tweaks: hover over a count to trace
its line, click on a month to see more detailed activity info below.

<figure class="my-6">
  <video src="https://assets.tangled.network/blog/blueprint-activity-light.mp4" class="w-full h-auto rounded-lg dark:hidden" autoplay loop muted playsinline aria-label="The profile activity graph"></video>
  <video src="https://assets.tangled.network/blog/blueprint-activity-dark.mp4" class="hidden w-full h-auto rounded-lg dark:block" autoplay loop muted playsinline aria-label="The profile activity graph"></video>
</figure>

## Knot 1.20.1 is out

- Fixes `go get` from knots: `GOPROXY=direct` fetches broke on
  shallow boundaries, and the Go module proxy hit "bad band" errors on
  sha256 repos.
- No more manual `requestCrawl` after upgrading: the knot asks once
  it's live, and `index.tangled.network` is the default crawler.
- `knot doctor` checks your knot's crawler status;
  `knot admin repair-handover` repairs a stuck handover.
- `lfs.store_path` has a default now.
- Only collaborators can delete issues, PRs and other contribution
  records, and collaborators can manage label definitions.
- Pushes to the spindle no longer stall behind one stuck repo.
- The container image is multi-arch, and there's an example nginx
  config with WebSocket handling.
- The Go knot is gone from the tree. Still on it? Follow the
  [knot 2 upgrade guide](https://tangled.org/docs/upgrading/knot-2/),
  then [upgrading knots and spindles](https://tangled.org/docs/upgrading/knots-and-spindles/).
