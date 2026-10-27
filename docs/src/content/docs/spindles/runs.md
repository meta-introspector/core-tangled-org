---
title: Runs, logs, and artifacts
description:
  Find pipeline runs, follow live logs, read commit statuses, start
  manual runs, and know where logs are kept.
---

Every run your spindle executes is listed on the repository's
**Pipelines** tab. The list and the logs come straight from the spindle,
so they're only available while that spindle is reachable.

## The pipelines list

Open a repository and select **Pipelines**. Each card is one pipeline:
the trigger (**Push to** a branch or tag, **Pull request** from a
branch, or **Manual dispatch**), the commit, and the status of each
workflow in it.

- The tabs filter by trigger: **All**, **Push**, **Pull request**.
  Manual and scheduled runs only appear under **All**.
- The search box narrows the list by commit hash, branch or tag, pull
  request source branch, or workflow name.
- The list goes back 250 runs.

A pipeline's overall status is derived from its workflows. Each workflow
is one of `pending`, `scheduled`, `running`, `success`, `failed`,
`timeout` or `cancelled`.

If the spindle can't be reached, the page says **Could not reach**
followed by the spindle's hostname, and the rest of the repository still
works.

## Live logs

Select a workflow to open its log view. Steps are listed in order,
starting with the spindle's own steps such as **Clone repository into
workspace**. While the workflow runs, output streams in live; when it
finishes, the same view replays the stored log.

Start with the first failed step; later errors are usually consequences
of it. A workflow can also fail before any of your steps start, when the
image, dependencies or a field in the file is invalid; that error shows
in the log too. Secret values are masked as `***`.

### Logs in a terminal

If the knot operator configured a CI log address, `git push` prints a
command to follow the run's logs in your terminal:

```sh
ssh -t -p 3333 logs.example.com did:plc:… 4f1c…
```

Run it as printed; the host, port, repository DID and commit come from
the deployment.

### Debug shell

On microVM spindles with debug SSH enabled, a failed step keeps the VM
alive for a grace period (5 minutes by default). The log ends with a
**Debug shell** step:

```
Workflow failed, connect within 5m0s to debug until shell exit or workflow timeout:
    ssh -t …
```

Connect with an SSH key that has push access to the repository. You land
in the VM as the workflow user, with the workspace, environment and
secrets of the failed run. The VM is destroyed when you exit the shell
or the workflow timeout is reached.

## Commit statuses

Commit lists, the commit page and the repository's front page show each
commit's pipeline status next to it, and pull requests show the status
of their commits. These come from the repository's spindle. Statuses
aren't stored anywhere else: changing the repository's spindle hides the
old ones.

## Manual runs

A manual run executes workflows at a commit you choose, regardless of
their `when` conditions. Anyone with push access to the repository can
start one. You can pick which workflows to run and pass inputs, which
steps read as `TANGLED_INPUT_<KEY>` variables. A manual run of a fork's
code is untrusted and gets no secrets, caches or ID tokens. Cancelling a
pipeline stops its workflows but keeps the pipeline and its logs.

## Where logs and artifacts live

Pipelines, workflow statuses and logs belong to the spindle, not to your
account or your knot. How long logs are kept is up to the spindle's
operator.

Spindles don't collect build outputs. To keep a binary or archive,
upload it from a step: push a container image, or upload to object
storage.

:::caution

Switching a repository to a different spindle drops access to its run
history, logs and statuses. They stay on the old spindle and don't move.

::: [Workflow reference](/docs/spindles/workflows/) explains triggers and
statuses in detail; [What spindles do](/docs/spindles/) covers how a push
becomes a run.
