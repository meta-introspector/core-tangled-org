<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import TicketCard from "$lib/components/repo/tickets/TicketCard.svelte";
	import type { IssueSummary, PullSummary } from "$lib/components/repo/types";

	const issue: IssueSummary = {
		uri: "at://did:plc:3p7ejjxnufohsygt5vbyxb2i/sh.tangled.repo.issue/3mrkgcxb4m422",
		rkey: "3mrkgcxb4m422",
		title: "Add a full trending repositories view",
		state: "open",
		authorHandle: "joshka.net",
		authorDid: "did:plc:3p7ejjxnufohsygt5vbyxb2i",
		createdAt: "2025-06-01T10:30:00Z",
		commentCount: 3
	};

	const pull: PullSummary = {
		uri: "at://did:plc:author/sh.tangled.repo.pull/3pull0",
		rkey: "3pull0",
		title: "Generate skeletons from real pull request cards",
		state: "open",
		authorHandle: "dawn.tngl.sh",
		authorDid: "did:plc:author",
		createdAt: "2026-08-19T12:00:00Z",
		commentCount: 5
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
<Story name="Issue Plain" args={{ border: false, shadow: false, background: false }} />
<Story name="Pull Open" args={{ ticket: pull, isPull: true }} />
<Story name="Pull Merged" args={{ ticket: { ...pull, state: "merged" }, isPull: true }} />
<Story name="Pull Closed" args={{ ticket: { ...pull, state: "closed" }, isPull: true }} />
