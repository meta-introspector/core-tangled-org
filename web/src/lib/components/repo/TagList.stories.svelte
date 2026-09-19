<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import TagList from "$lib/components/repo/TagList.svelte";
	import TagCard from "$lib/components/repo/TagCard.svelte";
	import type { TagSummary } from "$lib/components/repo/types";

	const tags = [
		{
			name: "v1.0.0",
			hash: "0123456789abcdef",
			commitHash: "0123456789abcdef",
			when: "2026-07-28T09:00:00Z",
			message: "first stable release"
		},
		{
			name: "v0.9.0",
			hash: "abcdef0123456789",
			commitHash: "abcdef0123456789",
			when: "2026-07-20T09:00:00Z"
		}
	];

	// capture a full page with both annotated and lightweight tags
	const captureTags: TagSummary[] = Array.from({ length: 30 }, (_, index) => {
		const hash = `${String(index).padStart(4, "0")}789abcdef0123456789abcdef0123456`.slice(
			0,
			40
		);
		const annotated = index % 3 !== 2;
		return {
			name: `v1.${index}.0`,
			hash,
			commitHash: hash,
			when: "2026-08-19T12:00:00Z",
			...(annotated
				? {
						taggerName: "dawn",
						message:
							index % 2 === 0
								? `release v1.${index}.0\n\ngenerated loading geometry and panel edges`
								: `release v1.${index}.0`
					}
				: {})
		};
	});

	const { Story } = defineMeta({
		title: "Repo/TagList",
		component: TagList,
		tags: ["autodocs"],
		args: { ownerHandle: "dawn", repoName: "tangled", tags }
	});
</script>

<Story name="Latest tag and release history" />
<Story name="Tag without timestamp" args={{ tags: [tags[1]] }} />
<Story name="No tags" args={{ tags: [] }} />
<Story name="Skeleton fixture" asChild>
	<div class="flex flex-col gap-4xl py-xs md:gap-none">
		{#each captureTags as tag (tag.name)}
			<TagCard ownerHandle="dawn" repoName="tangled" {tag} />
		{/each}
	</div>
</Story>
