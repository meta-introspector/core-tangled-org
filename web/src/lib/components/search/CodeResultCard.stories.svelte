<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import CodeResultCard from "$lib/components/search/CodeResultCard.svelte";
	import type { FileResult } from "$lib/api/lexicons/types/org/tangled/temp/search/searchCode";

	const sampleResult: FileResult = {
		commit: "75fec242",
		path: "src/lib/components/repo/FileCardHeader.svelte",
		language: "Svelte",
		branches: ["main", "feature/search"],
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
			}
		]
	};

	const { Story } = defineMeta({
		title: "Search/CodeResultCard",
		component: CodeResultCard,
		tags: ["autodocs"],
		args: {
			result: sampleResult
		}
	});
</script>

<Story name="Global Search (with repo header)" />
