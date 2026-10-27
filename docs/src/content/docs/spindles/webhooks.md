---
title: Webhooks
description:
  Send a repository's push, rename and pull request events to your own
  HTTP endpoint, and inspect or retry deliveries.
---

A webhook sends an HTTP `POST` with a JSON body to a URL you choose
whenever something happens in a repository. Webhooks are stored and
delivered by the repository's **spindle**, so a repository needs a
spindle selected before it can have any.

## Adding a webhook

1. Open the repository's **Settings → Hooks** and select **New
   webhook**.
2. **Payload URL**: the endpoint that receives the requests, for example
   `https://example.com/webhook`.
3. **Secret** (optional): if set, every request is signed with
   HMAC-SHA256 so your endpoint can verify it. Leave it blank to send
   unsigned requests.
4. **Events**: pick at least one (see below).
5. **Active**: leave on to start delivering right away.
6. Select **Add**.

Repository owners and collaborators can manage webhooks. If **Settings →
Hooks** asks you to **Authorize webhooks**, sign in again: webhook
access was added to the app's permissions after your session started.

To change a webhook, select **Edit**. Leave **New secret** blank to keep
the existing secret, or tick **Remove the existing secret** to stop
signing. The toggle next to each webhook pauses and resumes it without
deleting it.

## Events

| Option                   | Event name                 | Sent when                                 |
| ------------------------ | -------------------------- | ----------------------------------------- |
| Push events              | `push`                     | A branch or tag is updated on the knot.   |
| Repository renamed       | `repository:renamed`       | The repository's name changes.            |
| Pull request opened      | `pull_request:created`     | A pull request is opened.                 |
| Pull request resubmitted | `pull_request:resubmitted` | A new round is pushed to a pull request.  |
| Pull request merged      | `pull_request:merged`      | A pull request is merged.                 |
| Pull request closed      | `pull_request:closed`      | A pull request is closed without merging. |
| Pull request reopened    | `pull_request:reopened`    | A closed pull request is reopened.        |

The event name arrives in the `X-Tangled-Event` header. Issue events
aren't available yet.

## Receiving a delivery

Your endpoint should:

1. Read the raw request body before parsing it. The signature covers
   those exact bytes.
2. If you set a secret, check `X-Tangled-Signature-256` and reject the
   request if it's missing or wrong.
3. Route on `X-Tangled-Event`.
4. Respond with a `2xx` status within 30 seconds. Queue slow work and
   respond first.

[Webhook payloads](/docs/reference/webhooks/) has the headers, every payload
field, and signature verification code.

## Deliveries and retries

Each webhook's **Deliveries** page lists recent attempts with the
payload URL, the request body, the response status and body, and whether
it succeeded. The spindle keeps the last 50 deliveries per webhook.
Select **Retry** to send a delivery again; the retry is signed with the
webhook's current secret and gets a new delivery id.

The spindle tries each delivery up to 3 times, backing off from 1 second
up to 10 seconds, when the connection fails or your endpoint returns a
`5xx` status. A `4xx` response is recorded as a failure and not retried,
so only return `4xx` when the same request can never succeed. Deliveries
are not retried later beyond those 3 attempts.

Requests are sent from the spindle's network, not from the web app. The
spindle refuses to deliver to private and internal addresses and doesn't
follow redirects, so the payload URL must be a public address that
answers directly. If many events arrive at once and the spindle's
delivery queue is full, the event is recorded as a failed delivery
instead of being sent; retry it from the **Deliveries** page.

:::caution

Webhooks live on the spindle. Switching the repository to another
spindle makes the old spindle delete the repository's webhooks and
delivery history; recreate them on the new spindle.

::: [Webhook payloads](/docs/reference/webhooks/) documents the request
format; [What spindles do](/docs/spindles/) explains the spindle's role.
