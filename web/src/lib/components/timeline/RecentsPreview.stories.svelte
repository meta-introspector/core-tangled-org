<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import RecentsPreview from "$lib/components/timeline/RecentsPreview.svelte";
	import type { RecentItemData } from "$lib/components/timeline/types";

	const items: RecentItemData[] = [
		{
			kind: "repo",
			visited: "2025-06-04T09:00:00Z",
			ownerHandle: "tangled.org",
			ownerDid: "did:plc:3p7ejjxnufohsygt5vbyxb2i",
			name: "core"
		},
		{
			kind: "issue",
			visited: "2025-06-03T18:20:00Z",
			ownerHandle: "tangled.org",
			repoName: "core",
			title: "Knot fails to announce itself after a cold restart",
			issueId: 412,
			open: true
		},
		{
			kind: "pull",
			visited: "2025-06-02T12:00:00Z",
			ownerHandle: "alice.tngl.sh",
			repoName: "spindle",
			title: "Add a microvm engine to the pipeline runner",
			pullId: 77,
			state: "merged"
		},
		{
			kind: "issue",
			visited: "2025-06-01T08:00:00Z",
			ownerHandle: "alice.tngl.sh",
			repoName: "spindle",
			title: "Runner leaks a tap device per cancelled job",
			issueId: 9,
			open: false
		}
	];

	const { Story } = defineMeta({
		title: "Timeline/RecentsPreview",
		component: RecentsPreview,
		tags: ["autodocs"],
		args: { items }
	});
</script>

<Story name="Default" />

<Story name="Empty" args={{ items: [] }} />
