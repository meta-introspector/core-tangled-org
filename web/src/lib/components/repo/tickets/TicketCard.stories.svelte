<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { expect, userEvent, within } from "storybook/test";
	import TicketCard from "#lib/components/repo/tickets/TicketCard.svelte";
	import type { CanonicalResourceUri, Did } from "@atcute/lexicons/syntax";
	import type { IssueSummary, PullSummary } from "#lib/components/repo/types.ts";

	const ISSUE_URI: CanonicalResourceUri =
		"at://did:plc:3p7ejjxnufohsygt5vbyxb2i/org.tangled.track.ticket/3mrkgcxb4m422";
	const ISSUE_AUTHOR: Did = "did:plc:3p7ejjxnufohsygt5vbyxb2i";

	const issue: IssueSummary = {
		uri: ISSUE_URI,
		rkey: "3mrkgcxb4m422",
		title: "Add a full trending repositories view",
		state: "open",
		authorHandle: "erin.tngl.sh",
		authorDid: ISSUE_AUTHOR,
		createdAt: "2025-06-01T10:30:00Z",
		commentCount: 3
	};

	const pull: PullSummary = {
		uri: "at://did:plc:author/sh.tangled.repo.pull/3pull0",
		rkey: "3pull0",
		title: "Generate skeletons from real pull request cards",
		state: "open",
		authorHandle: "alice.tngl.sh",
		authorDid: "did:plc:author",
		createdAt: "2026-08-19T12:00:00Z",
		commentCount: 5
	};

	const flaggedIssue: IssueSummary = {
		...issue,
		moderation: { level: "warn", target: ISSUE_URI }
	};
	const hiddenAuthorIssue: IssueSummary = {
		...issue,
		moderation: { level: "hide", target: ISSUE_AUTHOR }
	};

	const { Story } = defineMeta({
		title: "Repo/Tickets/TicketCard",
		component: TicketCard,
		tags: ["autodocs"],
		args: {
			ownerHandle: "tangled.org",
			repoName: "core",
			ticket: issue
		}
	});
</script>

<Story name="Issue Open" />
<Story name="Issue Closed" args={{ ticket: { ...issue, state: "closed" } }} />
<Story name="Issue No comments" args={{ ticket: { ...issue, commentCount: 0 } }} />
<Story name="Issue Plain" args={{ border: false, background: false }} />
<Story name="Pull Open" args={{ ticket: pull, isPull: true }} />
<Story name="Pull Merged" args={{ ticket: { ...pull, state: "completed" }, isPull: true }} />
<Story name="Pull Closed" args={{ ticket: { ...pull, state: "closed" }, isPull: true }} />

<Story name="Issue Flagged" args={{ ticket: flaggedIssue }} />
<Story name="Issue Hidden author" args={{ ticket: hiddenAuthorIssue }} />
<Story
	name="Issue Flagged revealed"
	args={{ ticket: flaggedIssue }}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await userEvent.click(canvas.getByRole("button", { name: "Show anyway" }));
		await expect(canvas.getByText(issue.title)).toBeInTheDocument();
	}}
/>
<Story
	name="Issue Flagged plain"
	args={{ ticket: flaggedIssue, border: false, background: false }}
/>
