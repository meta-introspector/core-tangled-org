<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import CodeResultCard from "#lib/components/search/CodeResultCard.svelte";
	import { searchResults, jumpSeparatorsResult } from "#fixtures/search.ts";

	const { Story } = defineMeta({
		title: "Search/CodeResultCard",
		component: CodeResultCard,
		tags: ["autodocs"],
		args: {
			result: jumpSeparatorsResult
		}
	});
</script>

<Story name="Default" />

<Story name="Search results feed">
	{#snippet template()}
		<div class="flex flex-col gap-md">
			{#each searchResults.slice(17, 26) as result (`${result.repo.did}/${result.commit}/${result.path}`)}
				<CodeResultCard {result} />
			{/each}
		</div>
	{/snippet}
</Story>
