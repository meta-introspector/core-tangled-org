---
title: What spindles do
description:
  Spindles are Tangled's CI runners. They watch your knot for pushes and
  run the workflows in .tangled/workflows/.
sidebar:
  order: 0
---

A spindle is Tangled's CI runner. It watches the knot that hosts your
repository, and when you push it runs the workflow files in
`.tangled/workflows/` on that commit. You can use Tangled's hosted
spindle or [run your own](/docs/self-hosting/spindle/).

```yaml
# .tangled/workflows/test.yml
when:
  - event: push
    branch: main

engine: nixery

dependencies:
  nixpkgs:
    - go

steps:
  - name: test
    command: go test ./...
```

Dependencies are [nixpkgs](https://search.nixos.org) package names.
There is no action marketplace and no toolchain setup step.
[Writing workflows](/docs/spindles/writing-workflows/) walks through a first
workflow.

## Engines at a glance

Each workflow picks an engine with the `engine` field.

| Engine    | Runs on                                                                                                               | Use it for                                                                                 |
| --------- | --------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------ |
| `nixery`  | One OCI container per workflow (Docker or Podman), image built from your Nix packages by [Nixery](https://nixery.dev) | Most builds and tests.                                                                     |
| `microvm` | A QEMU microVM with its own network namespace and DNS filtering                                                       | Stronger isolation, NixOS services (`services.postgresql.enable: true`), Docker inside CI. |
| `dummy`   | Nothing; steps are accepted but not executed                                                                          | Testing spindle itself.                                                                    |

Porting a nixery workflow to microVM is usually a matter of changing
`engine: nixery` to `engine: microvm`. The
[workflow reference](/docs/spindles/workflows/#engines) lists what each
engine accepts.

## From push to run

1. You push to your knot.
2. The spindle notices the new commit. It ignores refs other than
   branches and tags, and pushes made with the `skip-ci` push option.
3. It reads the workflow files at the pushed commit and keeps those
   whose `when` block matches the event, branch or tag, and changed
   paths. If none match, nothing runs.
4. Each matching workflow becomes a run in a pipeline. The repository's
   **Pipelines** tab and the commit show its status and logs.

Push webhooks fire at step 2, even when CI is skipped. See
[Webhooks](/docs/spindles/webhooks/).

Secrets are stored on the spindle, and only people with access to the
repository's settings can manage them. See
[Secrets](/docs/spindles/secrets/).

[Workflow reference](/docs/spindles/workflows/) documents every field;
[Runs, logs, and artifacts](/docs/spindles/runs/) covers watching runs.
[How data moves](/docs/architecture/data-flow/) explains what happens behind
this.
