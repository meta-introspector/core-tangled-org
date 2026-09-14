<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import FileMatch from "$lib/components/search/FileMatch.svelte";
	import type { FileResult } from "$lib/api/lexicons/types/org/tangled/temp/search/searchCode";

	const sampleResult: FileResult = {
		commit: "75fec242",
		path: "src/lib/components/repo/FileCardHeader.svelte",
		language: "Svelte",
		repo: {
			createdAt: "2026-09-01T00:00:00.000Z",
			did: "did:plc:dawnrepo123",
			slug: "tangled",
			owner: {
				did: "did:plc:dawn123",
				handle: "dawn.tangled.org"
			},
			starCount: 42
		},
		ranges: [{ start: 24, end: 38 }],
		chunks: [
			{
				lineStart: 12,
				content:
					"interface Props {\n\topen?: boolean;\n\tcollapsible?: boolean;\n\ttitle: Snippet;\n}",
				highlights: [{ start: 35, end: 46 }]
			},
			{
				lineStart: 30,
				content:
					'<div class="flex justify-between rounded-t-sm border border-border-default">\n\t{@render title()}\n</div>',
				highlights: [{ start: 13, end: 28 }]
			}
		]
	};

	const { Story } = defineMeta({
		title: "Search/FileMatch",
		component: FileMatch,
		tags: ["autodocs"],
		args: {
			result: sampleResult
		}
	});
</script>

<Story name="Standard Result" />

<Story
	name="Without Language"
	args={{
		result: {
			...sampleResult,
			language: undefined
		}
	}}
/>

<Story
	name="Many Chunks"
	args={{
		result: {
			...sampleResult,
			chunks: [
				{
					lineStart: 1,
					content: "line one\nline two\nline three",
					highlights: [{ start: 0, end: 4 }]
				},
				{
					lineStart: 10,
					content: "line ten\nline eleven",
					highlights: [{ start: 5, end: 8 }]
				},
				{
					lineStart: 20,
					content: "line twenty\nline twenty-one",
					highlights: [{ start: 5, end: 11 }]
				},
				{
					lineStart: 30,
					content: "line thirty\nline thirty-one",
					highlights: [{ start: 5, end: 11 }]
				}
			]
		}
	}}
/>
