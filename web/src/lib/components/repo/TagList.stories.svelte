<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import TagList from "#lib/components/repo/TagList.svelte";
	import TagCard from "#lib/components/repo/TagCard.svelte";
	import { skeletonTags } from "#lib/components/repo/TagList.samples.ts";

	const tags = [
		{
			name: "v1.0.0",
			commitHash: "0123456789abcdef",
			when: "2026-07-28T09:00:00Z",
			message: "first stable release"
		},
		{
			name: "v0.9.0",
			commitHash: "abcdef0123456789",
			when: "2026-07-20T09:00:00Z"
		}
	];

	const { Story } = defineMeta({
		title: "Repo/TagList",
		component: TagList,
		tags: ["autodocs"],
		args: { ownerHandle: "alice", repoName: "tangled", tags }
	});
</script>

<Story name="Latest tag and release history" />
<Story name="Tag without timestamp" args={{ tags: [tags[1]] }} />
<Story name="No tags" args={{ tags: [] }} />
<Story name="Skeleton fixture" asChild>
	<div class="flex flex-col gap-4xl py-xs md:gap-none">
		{#each skeletonTags as tag (tag.name)}
			<TagCard ownerHandle="alice" repoName="tangled" {tag} />
		{/each}
	</div>
</Story>
