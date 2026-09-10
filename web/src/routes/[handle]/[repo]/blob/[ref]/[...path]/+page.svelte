<script lang="ts">
	import type { ResourceUri } from "@atcute/lexicons";
	import type { Did } from "@atcute/lexicons/syntax";
	import { isMarkdownFile } from "$lib/markup";
	import Bones from "$lib/components/ui/Bones.svelte";
	import blobCode from "$lib/bones/repo-blobview--code-file.bones.json";
	import blobMarkdown from "$lib/bones/repo-blobview--markdown-skeleton-fixture.bones.json";
	import BlobView from "$lib/components/repo/BlobView.svelte";
	import { rawBlobHref } from "$lib/components/repo/urls";
	import Pending from "$lib/components/ui/Pending.svelte";

	let { data } = $props();
</script>

<Pending>
	{#snippet skeleton()}
		<Bones capture={isMarkdownFile(data.path) ? blobMarkdown : blobCode} />
	{/snippet}
	{@const repo = await data.repo}
	{@const blob = await data.blob}
	<BlobView
		ownerHandle={repo.ownerHandle}
		repoName={repo.name}
		rawHref={rawBlobHref(repo.ownerHandle, repo.name, blob.ref, blob.path)}
		{blob}
		blameSource={{
			bobbinUrl: data.publicConfig.bobbinUrl,
			repo: repo.uri as ResourceUri,
			repoDid: repo.repoDid as Did | undefined
		}}
	/>
</Pending>
