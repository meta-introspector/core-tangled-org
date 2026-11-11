---
title: Engines
description:
  The engines a spindle runs workflows on, how they differ, and the
  fields each one adds to a workflow.
---

An **engine** is what runs a workflow: a container per step, a microVM,
or a machine in your own Namespace workspace. Every workflow picks one
with the required [`engine`](/docs/spindles/workflows/#engine) field, and
each workflow in a pipeline can pick a different one.

The [common fields](/docs/spindles/workflows/) apply to every workflow.
Each engine then adds its own fields on top, for images, dependencies
and machines, described below.

| Engine      | Runs on                                                                                                 | Use it for                                                                  |
| ----------- | ------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------- |
| `nixery`    | A fresh Docker or Podman container for each step, with the image built from your Nix packages by Nixery | Short, stateless builds and tests.                                          |
| `microvm`   | The whole workflow inside its own microVM, with a choice of images                                      | Stronger isolation, NixOS services such as PostgreSQL, Docker inside CI.    |
| `namespace` | A machine in your own [Namespace](https://namespace.so) workspace, Linux or macOS                       | If you're already using Namespace for CI, or need easy multi-arch machines. |

With nixery, state persists across steps only in the
`/tangled/workspace` directory. With microvm and namespace, files,
packages and services persist for the whole workflow.

Which engines and images exist depends on the spindle operator. You can
even write your own engines.

## Nixery engine

Each step runs in a fresh container built by Nixery from your
dependencies. The workspace is shared between steps; nothing else is.

```yaml
engine: nixery
dependencies:
  nixpkgs: [go]
```

### Dependencies

The `dependencies` field lets you define which dependencies to get, and
from where. It's a key-value map, with the key being the registry to
fetch dependencies from, and the value being the list of dependencies to
fetch.

The registry URL syntax can be found
[in the Nix manual](https://nix.dev/manual/nix/2.18/command-ref/new-cli/nix3-registry-add).

Say you want Node.js and Go from `nixpkgs`, and a package called
`my_pkg` you've made in your own repository at
`https://tangled.org/@example.com/my_pkg`:

```yaml
dependencies:
  # nixpkgs
  nixpkgs:
    - nodejs
    - go
  # unstable
  nixpkgs/nixpkgs-unstable:
    - bun
  # custom registry
  git+https://tangled.org/@example.com/my_pkg:
    - my_pkg
```

These dependencies are now available to every step.

### Complete nixery workflow

```yaml
# .tangled/workflows/build.yml

when:
  - event: ["push", "manual"]
    branch: ["main", "develop"]
  - event: ["pull_request"]
    branch: ["main"]

engine: "nixery"

# using the default values
clone:
  skip: false
  depth: 1
  submodules: true

dependencies:
  # nixpkgs
  nixpkgs:
    - nodejs
    - go
  # custom registry
  git+https://tangled.org/@example.com/my_pkg:
    - my_pkg

environment:
  GOOS: "linux"
  GOARCH: "arm64"
  NODE_ENV: "production"
  MY_ENV_VAR: "MY_ENV_VALUE"

steps:
  - name: "Build backend"
    command: "go build"
    environment:
      GOOS: "darwin"
      GOARCH: "arm64"
  - name: "Build frontend"
    command: "npm run build"
    environment:
      NODE_ENV: "production"
```

For another example, see the workflow
[Tangled uses to build the project](https://tangled.org/@tangled.org/core/blob/master/.tangled/workflows/build.yml).

## microVM engine

The whole workflow runs in one QEMU microVM, so files, installed
packages and running services carry over from one step to the next.
Steps run as the unprivileged `spindle-workflow` user in
`/workspace/repo`. The VM has outbound network access only, with private
address ranges blocked.

```yaml
engine: microvm
image: nixos
dependencies: [go, "unstable#zig", "github:nixos/nixpkgs#hello"]
registry:
  nixpkgs: github:nixos/nixpkgs/nixos-unstable
substituters:
  https://nix-community.cachix.org: "nix-community.cachix.org-1:..."
services:
  postgresql: true
virtualisation:
  docker: true
```

### Image

A workflow picks the image to boot with the top-level `image` field:

```yaml
engine: microvm
image: nixos
```

There are two flavours of images:

- **NixOS images** (e.g. `nixos`): the whole guest is built with Nix, so
  you can configure it from the workflow file itself. The
  `dependencies`, `services`, `virtualisation`, `registry` and
  `substituters` fields below are all understood here, and the guest
  builds and activates that configuration before any of your steps run.
- **Non-NixOS images** (e.g. `alpine`, `almalinux10`): there's no NixOS
  to configure, so the workflow-level config fields above have no
  effect. You still get a full machine to run steps in.

The available image names depend on what the spindle operator has
installed. `nixos`, `alpine` and `almalinux10` are the images built from
the Tangled repository. If `image` is omitted, the spindle's configured
default image is used (`nixos-x86_64` unless the operator changed it).

In every image, `nixpkgs` (as in `nix shell nixpkgs#hello` or
`<nixpkgs>`) is the nixpkgs revision the image was built from, and
`nix flake metadata nixpkgs` prints it. `unstable` is the latest
nixpkgs-unstable, as in `nix shell unstable#hello`.

### Dependencies

On the microVM engine, `dependencies` is a flat list of packages that
are made available to every step. This field only applies to **NixOS
images**; for other images, use the image's package manager in a step.

The guest builds a
[`nix develop`](https://nix.dev/manual/nix/2.18/command-ref/new-cli/nix3-develop)-style
devshell from your dependencies and uses it for each step. For example,
adding `pkg-config` and `openssl` is enough for the `openssl-sys` crate
to build in a Rust project.

A bare name like `go` is looked up in the image's nixpkgs, so it is the
same `go` as `nixpkgs#go` in a step. You can also point at any flake with
the `flakeref#attr` syntax, so `unstable#go` takes `go` from
nixpkgs-unstable and `github:nixos/nixpkgs#hello` pulls `hello` straight
out of that flake.

```yaml
dependencies:
  - go
  - unstable#zig
  - github:nixos/nixpkgs#hello
```

### Registry

The `registry` field remaps flake references, the same way
`nix registry` does. This lets you pin or alias the flakes used by
`dependencies`.

For example, pin `nixpkgs` to `nixos-unstable` so that the bare `go`
above resolves from unstable, and alias your own flake so you can use
`myflake#tool` in `dependencies`:

```yaml
registry:
  nixpkgs: github:nixos/nixpkgs/nixos-unstable
  myflake: github:me/x
```

### Substituters

The `substituters` field is a map of Nix binary cache URL to its trusted
public key. These are fed into the spindle's read proxy, so the guest
can substitute prebuilt paths from them instead of building everything
from scratch.

```yaml
substituters:
  https://nix-community.cachix.org: "nix-community.cachix.org-1:mB9FSh9qf2dCimDSUo8Zy7bkq5CX+/rkCWyvRCYg3Fs="
```

### Services and virtualisation

The `services` and `virtualisation` fields are passed straight through
to NixOS. Anything you could write under `services.*` or
`virtualisation.*` in a NixOS configuration, you can write here, and
it's brought up before any of your steps run.

As a convenience, `true` works as shorthand for `.enable = true`
anywhere an `enable` option exists (e.g. `virtualisation.docker: true`).

```yaml
services:
  postgresql:
    enable: true
    ensureDatabases: ["spindle-workflow"]
    ensureUsers:
      - name: spindle-workflow
        ensureDBOwnership: true

virtualisation:
  docker: true
```

### Debugging a failed run

If the operator enabled debug SSH, a microVM whose step fails is kept
alive for a grace period (5 minutes by default). The step's log ends
with a **Debug shell** entry containing the exact `ssh` command. You
need an SSH key with push access to the repository.

## Namespace engine

The workflow runs on a fresh [Namespace](https://namespace.so) instance in your
own workspace; this is done using [Workload
Federation](https://namespace.so/docs/federation) with the spindle's
[OIDC tokens](/docs/spindles/oidc/), so the spindle stores no Namespace
credential.

Steps run one after another on the same machine, so files and installed
packages stay from one step to the next. Where they run depends on the
machine's OS:

- **Linux:** in a container from `image`, as root, in
  `/tangled/workspace`. The container gets the machine's `/dev/kvm`, so
  steps can boot virtual machines of their own.
- **macOS:** on the machine itself, as the `runner` user in its login
  session, in `/Users/runner/tangled/workspace`. Xcode and Homebrew come
  with the machine, and `sudo` needs no password.

```yaml
engine: namespace
namespace:
  workspace: tenant_2dlq9rc32sn20 # required
  machine: linux/amd64:2x4 # or macos/arm64:6x14
  selectors: [macos.version=27.x] # base image, mostly for macos
  nix: false # install nix on macos without dependencies
image: docker.io/nixos/nix:latest # linux only
dependencies: [go, "unstable#zig"]
```

### Image and dependencies

On Linux, `image` is any OCI image Namespace can pull. Without it the
spindle's default image is used. The image needs `bash` and `git`, for
the checkout and the steps. macOS machines take no `image`; pick their
base with [`selectors`](#workspace-and-machine) instead.

`dependencies` is a list of Nix packages installed before your steps,
as on the [microVM engine](#dependencies-1): a bare name like `go` comes
from nixpkgs, and `flakeref#attr` takes a package from any flake. On
Linux it needs `nix` in the image, so it works with the default image
and not with, say, `golang:1.26`, where you install tools in a step. On
macOS the engine installs Nix first, which takes about 30 seconds. Set
`namespace.nix: true` to get Nix on macOS without listing any
dependencies.

### Trusting the spindle

Once per repo, the workspace's owner runs:

```sh
nsc auth trust-relationships add \
  --issuer https://tokens.spindle.tangled.network \
  --subject-match 'did:plc:yourrepodid:*' \
  --audience federation.namespaceapis.com \
  --grant '{"resource_type":"instance","resource_id":"*","actions":["create","get","destroy","exec"]}'
```

- `--issuer` is your spindle's [OIDC issuer](/docs/spindles/oidc/#choose-the-issuer-url).
- `--subject-match` is your repo's DID followed by `:*` for any branch,
  or `:refs/heads/main` for one. The token's subject is
  `<repo did>:<ref>`; see [the token](/docs/spindles/oidc/#the-token) for
  every claim and [when `ref` is empty](/docs/spindles/oidc/#when-ref-is-empty).
- `--grant` lets the run's token manage instances and nothing else in
  the workspace.

:::note

For self-hosted spindles, `--issuer` needs to be configured to point to
your spindle; perhaps something like `https://tokens.spindle.example.com`.
[Setting up OIDC](/docs/spindles/oidc/#for-operators) covers turning it on.

::::


If the workspace doesn't trust the run, the setup step fails and prints
the command for that repo.

Runs of code from outside the repo, like a pull request from a fork,
get no token and can't use the workspace.

### Workspace and machine

```yaml
engine: namespace
namespace:
  workspace: tenant_2dlq9rc32sn20
  machine: linux/arm64:4x8
image: docker.io/nixos/nix:latest
dependencies: [go]
steps:
  - name: test
    command: go test ./...
```

```yaml
engine: namespace
namespace:
  workspace: tenant_2dlq9rc32sn20
  machine: macos/arm64:6x14
  selectors: [macos.version=26.x, image.with=xcode-26]
steps:
  - name: test
    command: xcodebuild test -scheme App
```

- `workspace` (**required**) is the workspace's ID, which
  `nsc workspace describe` prints as `tenant_id`.
- `machine` is `os/arch:CPUxGB`, as in `nsc create --machine_type`.
  Workflows run on `linux` and `macos`; which architectures and sizes
  exist is up to Namespace and your workspace. Without it the spindle's
  default applies, usually `linux/amd64:2x4`.
- `selectors` is a list of `name=value` pairs that pick the machine's
  base image, such as `macos.version=27.x` or `image.with=xcode-26`. See
  Namespace's [base image
  selection](https://namespace.so/docs/architecture/compute/macos#base-image-selection).
- `nix: true` installs Nix on a macOS machine. It's implied by
  `dependencies`.

The instance is destroyed when the workflow ends. If the spindle goes
down first, Namespace ends it at a deadline 10 minutes past the
workflow's timeout.

## Dummy engine

`engine: dummy` accepts `steps` and `environment` and doesn't execute
anything. It exists for testing spindle itself.
