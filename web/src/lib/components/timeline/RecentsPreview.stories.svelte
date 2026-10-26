<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import RecentsPreview from "#lib/components/timeline/RecentsPreview.svelte";
	import RecentItem from "#lib/components/timeline/RecentItem.svelte";
	import { recentPath } from "#lib/components/timeline/recents.ts";
	import type { RecentItemData } from "#lib/components/timeline/types.ts";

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
			rkey: "412",
			open: true
		},
		{
			kind: "pull",
			visited: "2025-06-02T12:00:00Z",
			ownerHandle: "alice.tngl.sh",
			repoName: "spindle",
			title: "Add a microvm engine to the pipeline runner",
			rkey: "77",
			state: "completed"
		},
		{
			kind: "issue",
			visited: "2025-06-01T08:00:00Z",
			ownerHandle: "alice.tngl.sh",
			repoName: "spindle",
			title: "Runner leaks a tap device per cancelled job",
			rkey: "9",
			open: false
		},
		{
			kind: "pull",
			visited: "2025-05-31T14:30:00Z",
			ownerHandle: "bob.tngl.sh",
			repoName: "knot",
			title: "Refuse a fetch when the owner signature is missing",
			rkey: "31",
			state: "open"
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

<Story
	name="Skeleton fixture"
	args={{ items: items.slice(0, 5) }}
	parameters={{
		bones: {
			class: "w-full max-w-100"
		}
	}}
>
	{#snippet template()}
		<div class="relative flex flex-col rounded-b bg-background-default">
			<div class="absolute inset-y-0 w-px bg-border-default" style="left: 1.875rem"></div>
			{#each items.slice(0, 5) as item (recentPath(item))}
				<RecentItem {item} />
			{/each}
		</div>
	{/snippet}
</Story>

<Story name="Loading" args={{ items: new Promise(() => {}) }} />
