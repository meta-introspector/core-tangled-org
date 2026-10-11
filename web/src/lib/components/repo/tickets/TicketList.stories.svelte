<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import TicketList from "$lib/components/repo/tickets/TicketList.svelte";
	import type { IssueSummary, PullSummary } from "$lib/components/repo/types";

	const makeIssue = (
		rkey: string,
		title: string,
		state: IssueSummary["state"],
		commentCount: number
	): IssueSummary => ({
		uri: `at://did:plc:3p7ejjxnufohsygt5vbyxb2i/sh.tangled.repo.issue/${rkey}`,
		rkey,
		title,
		state,
		authorHandle: "erin.tngl.sh",
		authorDid: "did:plc:3p7ejjxnufohsygt5vbyxb2i",
		createdAt: "2025-06-01T10:30:00Z",
		commentCount
	});

	const issues: IssueSummary[] = [
		makeIssue("3mrkgcxb4m422", "Add a full trending repositories view", "open", 3),
		makeIssue("3mrkgcxb4m423", "Packfile push times out over the smart protocol", "open", 0),
		makeIssue("3mrkgcxb4m424", "Dark mode contrast on the issue label panel", "closed", 7)
	];

	const pulls: PullSummary[] = Array.from({ length: 50 }, (_, index) => ({
		uri: `at://did:plc:author/sh.tangled.repo.pull/3pull${index}`,
		rkey: `3pull${index}`,
		title: [
			"Generate skeletons from real pull request cards",
			"Preserve responsive card geometry",
			"Remove handwritten loading placeholders"
		][index % 3],
		state: index % 5 === 0 ? "completed" : index % 7 === 0 ? "closed" : "open",
		authorDid: `did:plc:author${index % 4}`,
		authorHandle: ["david.tngl.sh", "alice.example", "bob.example", "charlie.example"][
			index % 4
		],
		createdAt: "2026-08-19T12:00:00Z",
		commentCount: index % 9
	}));

	const { Story } = defineMeta({
		title: "Repo/Tickets/TicketList",
		component: TicketList,
		tags: ["autodocs"],
		args: {
			ownerHandle: "tangled.org",
			repoName: "core",
			tickets: issues
		}
	});
</script>

<Story name="Issues" />
<Story name="Issues Empty" args={{ tickets: [] }} />
<Story name="Pulls" args={{ tickets: pulls, isPull: true }} />
