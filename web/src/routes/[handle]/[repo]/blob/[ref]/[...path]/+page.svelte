<script lang="ts">
	import type { Did } from "@atcute/lexicons/syntax";
	import { isMarkdownFile } from "#lib/markup/index.ts";
	import Bones from "#lib/components/ui/Bones.svelte";
	import blobCode from "#lib/bones/repo-blobview--code-file.bones.json";
	import blobMarkdown from "#lib/bones/repo-blobview--markdown-skeleton-fixture.bones.json";
	import BlobView from "#lib/components/repo/BlobView.svelte";
	import { rawBlobHref } from "#lib/components/repo/urls.ts";
	import Pending from "#lib/components/ui/Pending.svelte";
	import Meta from "#lib/components/seo/Meta.svelte";
	import { fileCard } from "#lib/seo/og.ts";

	let { data } = $props();
</script>

<Pending>
	{#snippet skeleton()}
		<Bones capture={isMarkdownFile(data.path) ? blobMarkdown : blobCode} />
	{/snippet}
	{@const repo = await data.repo}
	{@const blob = await data.blob}
	<Meta
		title="{blob.path} at {blob.ref} · {repo.ownerHandle}/{repo.name} · Tangled"
		description={`${blob.path} in ${repo.ownerHandle}/${repo.name} on Tangled.`}
		image={fileCard(repo, blob, data.publicConfig.ogreUrl)}
	/>
	<BlobView
		ownerHandle={repo.ownerHandle}
		repoName={repo.name}
		rawHref={rawBlobHref(repo.ownerHandle, repo.name, blob.ref, blob.path)}
		{blob}
		blameSource={{
			bobbinUrl: data.publicConfig.bobbinUrl,
			repoDid: repo.repoDid as Did
		}}
	/>
</Pending>
