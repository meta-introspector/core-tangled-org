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

<Story name="Jumps Between Matches" />

<Story
	name="High Line Number (1185)"
	args={{
		result: highLineNumberResult
	}}
/>

<Story
	name="Many Matches (10 Chunks)"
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
