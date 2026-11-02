<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import FileMatch from "#lib/components/search/FileMatch.svelte";
	import {
		highLineNumberResult,
		jumpSeparatorsResult,
		manyMatchesResult,
		pathMatchOnlyResult,
		markdownResult
	} from "#fixtures/search.ts";

	const { Story } = defineMeta({
		title: "Search/FileMatch",
		component: FileMatch,
		tags: ["autodocs"],
		args: {
			result: jumpSeparatorsResult
		}
	});
</script>

<Story name="Jumps between matches" />

<Story
	name="High line number (1185)"
	args={{
		result: highLineNumberResult
	}}
/>

<Story
	name="Many matches (10 chunks)"
	args={{
		result: manyMatchesResult
	}}
/>

<Story
	name="Path match only"
	args={{
		result: pathMatchOnlyResult
	}}
/>

<Story
	name="Markdown result"
	args={{
		result: markdownResult
	}}
/>
