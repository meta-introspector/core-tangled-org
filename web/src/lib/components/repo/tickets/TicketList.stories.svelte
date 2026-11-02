<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import TicketList from "#lib/components/repo/tickets/TicketList.svelte";
	import type { ResolvedPathname } from "$app/types";
	import type { IssueSummary } from "#lib/components/repo/types.ts";
	import { issues, makeIssue, pulls } from "#lib/components/repo/tickets/TicketList.samples.ts";

	const label = (name: string, color: string) => ({
		key: `at://did:plc:repo/org.tangled.label.definition/${name}`,
		name,
		color,
		href: `/tangled.org/core/issues?label=${encodeURIComponent(name)}` as ResolvedPathname
	});

	const labelled: IssueSummary[] = [
		{
			...makeIssue("3mrkgcxb4m425", "Search results drop the label filter", "open", 2),
			labels: [label("bug", "#d73a4a"), label("search", "#1d76db")]
		},
		{
			...makeIssue("3mrkgcxb4m426", "Labels on the issue and pull request lists", "open", 5),
			labels: [
				label("enhancement", "#a2eeef"),
				label("good-first-issue", "#7057ff"),
				label("web", "#0e8a16"),
				label("documentation", "#0075ca"),
				label("needs-design", "#fbca04")
			]
		},
		makeIssue("3mrkgcxb4m427", "No labels on this one", "open", 0)
	];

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

<Story name="With labels" args={{ tickets: labelled }} />
