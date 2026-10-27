---
title: Secrets
description:
  Store tokens and passwords for a repository's workflows on its
  spindle, and how they reach your steps.
---

A repository secret is a named value, such as an API token, that your
workflows can read but that never appears in the repository. Secrets are
stored on the repository's spindle, not on your knot or with your
account provider.

## Adding a secret

1. Open the repository's **Settings → Pipelines**. A spindle must be
   selected.
2. Under **Secrets**, select **Add secret**.
3. Enter a **Name** (for example `CLOUDFLARE_API_TOKEN`) and a
   **Value**, then select **Add**.

The list shows each secret's name, when it was added, and by whom.
Values are never shown again; to change one, delete it and add it again.
Delete removes it from the spindle immediately, and runs that start
afterwards no longer see it.

Names can be 1 to 50 characters. Values can be up to 4096 characters.
Use names that are valid shell variable names, since that's how steps
read them.

## Using a secret in a step

Every secret is set as an environment variable in every step of every
workflow in the repository:

```yaml
steps:
  - name: Deploy
    command: pnpm exec wrangler deploy # reads $CLOUDFLARE_API_TOKEN
```

You don't list secrets in the workflow file. There's no per-workflow or
per-branch scoping: any workflow that runs for the repository gets all
of its secrets.

## Masking

The spindle replaces secret values with `***` in stored and streamed
logs. It also masks the base64 encoding of each value and each line of a
multi-line value. Masking is a safety net, not a guarantee: a step that
transforms a value (reverses it, hashes it, prints it one character at a
time) can still leak it, and anyone who can run a workflow can read the
secrets.

## Who can see and use secrets

- **Managing** secrets needs settings access to the repository on the
  spindle: the repository owner and collaborators.
- **Using** secrets only needs a run. Anyone who can push a branch or
  tag that matches a workflow can make a step print or send them
  somewhere. Treat push access as secret access.
- **Untrusted runs get no secrets.** When a run checks out code from
  another repository, such as a manual run of a fork, the spindle
  withholds secrets, caches and OIDC tokens. Pull requests from forks
  don't start runs automatically.
- **The spindle operator** can read secrets. They're stored in the
  spindle's database, or in OpenBao if the operator configured it
  ([Secrets with OpenBao](/docs/self-hosting/openbao/)). On our spindle that is
  us; run your own spindle if you want to hold them yourself.

:::note

Secrets live on one spindle. If you move the repository between our
spindle and your own, add them again there.

:::

## Avoiding long-lived secrets

For cloud providers that accept OpenID Connect, set
[`audience`](/docs/spindles/workflows/#audience) in the workflow instead of
storing a key. The spindle mints a short-lived token per run as
`TANGLED_ID_TOKEN`, masked like a secret. This needs the spindle
operator to have enabled OIDC.

[Writing workflows](/docs/spindles/writing-workflows/#recipes) has recipes
that use secrets for container registries and deployments.
