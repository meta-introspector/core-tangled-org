<script lang="ts">
	import { Skeleton } from "skullet/svelte";
	import BlobView from "#lib/components/repo/BlobView.svelte";
	import { codeBlob, markdownBlob } from "#lib/components/repo/BlobView.samples.ts";

	let { markdown = false }: { markdown?: boolean } = $props();
</script>

<Skeleton loading>
	<BlobView
		ownerHandle="alice"
		repoName="tangled"
		rawHref="/alice/tangled/raw/main/README.md"
		blob={markdown ? markdownBlob : codeBlob}
		language={markdown ? "Markdown" : "TypeScript"}
	/>
</Skeleton>
