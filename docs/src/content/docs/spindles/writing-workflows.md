---
title: Writing workflows
description:
  Add a CI workflow to a repository, choose triggers and an engine, and
  reuse ready-made recipes.
---

A workflow is a YAML file in `.tangled/workflows/` that tells your
repository's spindle what to run and when. This page walks through a
first workflow and the choices you'll make; the
[workflow reference](/docs/spindles/workflows/) lists every field.

Before a workflow can run, the repository needs a spindle: open the
repository's **Settings → Pipelines** and, under **Spindle**, run CI
with Tangled or select your own spindle. [What spindles do](/docs/spindles/)
explains how that works.

## Your first workflow

Create `.tangled/workflows/check.yml` in a Go repository whose default
branch is `main`:

```yaml
when:
  - event: [push, pull_request]
    branch: main

engine: microvm
image: nixos

dependencies:
  - go

steps:
  - name: Test
    command: go test ./...
```

Commit and push it:

```sh
git add .tangled/workflows/check.yml
git commit -m "Add CI workflow"
git push
```

The push itself is the first trigger. The spindle fetches the commit,
boots a NixOS microVM with Go installed, and runs `go test ./...` from
the repository root. Open the repository's **Pipelines** tab to watch
it; see [Runs, logs, and artifacts](/docs/spindles/runs/).

If a workflow file has a problem, `git push` prints it. Add
`-o verbose-ci` to see the report even when everything is fine.

## Choosing triggers

`when` is a list of conditions; the workflow runs if any of them
matches.

```yaml
when:
  - event: push
    branch: [main, "release-*"]
    tag: "v*"
  - event: pull_request
    branch: main
    types: [opened, synchronize, reopened, merged]
  - event: schedule
    schedule:
      - cron: "H 3 * * *"
        timezone: Europe/Berlin
  - event: manual
```

- **Push** needs `branch`, `tag`, or both. Add `paths` to run only when
  matching files changed.
- **Pull request** matches on the **target** branch. Only pull requests
  from a branch of the same repository start runs automatically; fork
  and patch pull requests don't.
- **Schedule** runs on the default branch's latest commit. `H` picks a
  stable, per-repository minute so scheduled jobs across a spindle don't
  all fire at once. Missed runs while the spindle is down are not
  replayed.
- **Manual** runs are started on request, at any commit. See
  [Manual runs](/docs/spindles/runs/#manual-runs).

To push without starting CI, use `git push -o skip-ci` (or `ci-skip`).

## Picking an engine

|                     | `microvm`                                                         | `nixery`                        |
| ------------------- | ----------------------------------------------------------------- | ------------------------------- |
| Isolation           | One VM per workflow                                               | One container per step          |
| State between steps | Files, packages and services persist                              | Only the workspace persists     |
| `dependencies`      | List of nixpkgs names or `flake#attr` (NixOS images only)         | Map of Nix registry to packages |
| Extras              | `image`, `services`, `virtualisation`, `registry`, `substituters` | none                            |

Pick `microvm` when you need a database, Docker, or a non-Nix
distribution (`image: alpine` or `almalinux10`). Pick `nixery` for
short, stateless steps on a spindle that offers it. Which engines and
images exist is up to the spindle's operator.

## Dependencies

On a NixOS microVM image, list packages by nixpkgs name, or reference
any flake:

```yaml
dependencies:
  - nodejs
  - pnpm
  - github:nixos/nixpkgs/nixos-unstable#bun
```

Use `registry` to pin `nixpkgs` once instead of on every entry, and
`substituters` to pull prebuilt paths from an extra binary cache. On
non-NixOS images, install packages in a step with the image's package
manager (`apk add go`, `dnf install -y go`).

## Environment and secrets

`environment` sets variables for every step; a step's own `environment`
overrides it. These values are part of the repository and anyone can
read them.

```yaml
environment:
  NODE_ENV: production
```

For tokens and passwords, add a secret under **Settings → Pipelines →
Secrets**. Secrets reach every step as environment variables and are
masked in logs. See [Secrets](/docs/spindles/secrets/). The spindle also sets
`CI=true` and `TANGLED_*` variables describing the run, such as
`TANGLED_SHA` and `TANGLED_REF_NAME`.

## Caching

Keep dependency downloads between runs with `cache`:

```yaml
cache:
  - key: pnpm-store
    hash: [pnpm-lock.yaml]
    fallback: true
    paths: [.pnpm-store]
```

`hash` ties the entry to the lockfile's content. `fallback: true`
restores the previous entry when the lockfile changed, so the run only
downloads what's new. Caches are only used for trusted runs, and only
when the spindle operator configured cache storage.

## Clone options

By default the spindle fetches only the triggering commit (depth 1),
plus tags and submodules. Fetch more history when a tool needs it, such
as `git describe`:

```yaml
clone:
  depth: 50
```

Set `clone.skip: true` when the workflow doesn't need the repository at
all.

## Recipes

### Lint, test and build a Node project

```yaml
when:
  - event: ["push", "pull_request"]
    branch: ["main"]

engine: microvm
image: nixos

dependencies:
  - pnpm

steps:
  - name: "Install dependencies"
    command: pnpm install --frozen-lockfile
  - name: "Lint and test"
    command: |
      pnpm run lint
      pnpm test
  - name: "Build"
    command: pnpm run build
```

### Check formatting

```yaml
when:
  - event: ["push", "pull_request"]
    branch: ["main"]

engine: microvm
image: alpine # slimmer image for checking the formatting

steps:
  - name: "Install go"
    command: apk add go
  - name: "Check formatting"
    command: test -z $(gofmt -l .)
```

### Build a Rust project that links OpenSSL

```yaml
when:
  - event: ["push", "pull_request"]
    branch: ["main"]

engine: microvm
image: nixos

dependencies:
  - gcc
  - cargo
  - rustc
  - clippy
  - rustfmt
  - pkg-config # exports PKG_CONFIG_PATH for the libraries below
  - openssl # the C library + headers openssl-sys links against

steps:
  - name: "Check formatting"
    command: cargo fmt --check
  - name: "Clippy"
    command: cargo clippy --all-targets -- -D warnings
  - name: "Test"
    command: cargo test --all
  - name: "Release build"
    command: cargo build --release
```

### Run migrations and integration tests against PostgreSQL

```yaml
when:
  - event: ["push", "pull_request"]
    branch: ["main"]

engine: microvm
image: nixos

environment:
  DATABASE_URL: "postgresql:///spindle-workflow?host=/run/postgresql"

dependencies:
  - gcc
  - cargo
  - rustc
  - pkg-config
  - openssl
  - sqlx-cli

services:
  postgresql:
    enable: true
    # has to be same name as the user for peer auth to work automatically
    ensureDatabases: ["spindle-workflow"]
    ensureUsers:
      - name: spindle-workflow
        ensureDBOwnership: true

steps:
  - name: "Run migrations"
    command: sqlx migrate run
  - name: "Integration tests"
    command: cargo test --all
```

### Build and push a Docker image on tag

`REGISTRY_USER` and `REGISTRY_TOKEN` are repository secrets.

```yaml
when:
  - event: ["push"]
    tag: ["v*"]

engine: microvm
image: nixos

virtualisation:
  docker: true

steps:
  - name: "Build and push to ghcr.io"
    command: |
      set -euo pipefail

      echo "$REGISTRY_TOKEN" | docker login ghcr.io -u "$REGISTRY_USER" --password-stdin
      image="ghcr.io/$REGISTRY_USER/myapp:$TANGLED_REF_NAME"

      docker build -t "$image" -t "ghcr.io/$REGISTRY_USER/myapp:latest" .
      docker push "$image"
      docker push "ghcr.io/$REGISTRY_USER/myapp:latest"
```

### Deploy to Cloudflare Workers on tag

```yaml
# .tangled/workflows/deploy.yml
when:
  - event: ["push"]
    tag: ["v*"]

engine: microvm
image: nixos

dependencies:
  - pnpm

steps:
  - name: "Install dependencies"
    command: pnpm install --frozen-lockfile
  - name: "Deploy worker"
    # `wrangler` picks up `CLOUDFLARE_API_TOKEN` from the env.
    # set it under **Settings → Pipelines → Secrets**.
    command: pnpm exec wrangler deploy
```

### Authenticate to a cloud provider without a stored key

If the spindle operator enabled OIDC, set `audience` and exchange
`TANGLED_ID_TOKEN` for short-lived cloud credentials. Configure the
provider to trust the spindle's issuer and to check the token's
`repository` and `ref` claims.

```yaml
when:
  - event: push
    branch: main

engine: microvm
image: nixos
audience: sts.amazonaws.com

dependencies:
  - awscli2

steps:
  - name: "Deploy"
    command: |
      echo "$TANGLED_ID_TOKEN" > /tmp/token
      export AWS_ROLE_ARN=arn:aws:iam::123456789012:role/deploy
      export AWS_WEB_IDENTITY_TOKEN_FILE=/tmp/token
      aws s3 sync dist/ s3://my-bucket/
```

The [workflow reference](/docs/spindles/workflows/) documents every field
used above.
