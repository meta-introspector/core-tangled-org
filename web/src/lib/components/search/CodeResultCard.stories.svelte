<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import CodeResultCard from "#lib/components/search/CodeResultCard.svelte";
	import {
		searchResults,
		highLineNumberResult,
		jumpSeparatorsResult,
		manyMatchesResult,
		pathMatchOnlyResult,
		markdownResult
	} from "#fixtures/search.ts";

	const { Story } = defineMeta({
		title: "Search/CodeResultCard",
		component: CodeResultCard,
		tags: ["autodocs"],
		args: {
			result: jumpSeparatorsResult
		}
	});
</script>

<Story name="Jumps Between Matches" />

<Story
	name="High Line Number (1185)"
	args={{
		result: highLineNumberResult
	}}
/>

<Story
	name="Many Matches (Disclosure)"
	args={{
		result: manyMatchesResult
	}}
/>

<Story
	name="Path Match Only"
	args={{
		result: pathMatchOnlyResult
	}}
/>

<Story
	name="Markdown Result"
	args={{
		result: markdownResult
	}}
/>

<Story name="Search Results Feed">
	{#snippet template()}
		<div class="flex flex-col gap-md">
			{#each searchResults.slice(17, 26) as result (`${result.repo.did}/${result.commit}/${result.path}`)}
				<CodeResultCard {result} />
			{/each}
		</div>
	{/snippet}
</Story>
