<script lang="ts">
	import { page } from "$app/state";
	import Skeleton from "#lib/components/ui/Skeleton.svelte";
	import { rethrow } from "#lib/components/ui/rethrow.svelte";
	import Pending from "#lib/components/ui/Pending.svelte";
	import Meta from "#lib/components/seo/Meta.svelte";
	import { stringCard } from "#lib/seo/og.ts";
	import { repoMarkupContext } from "#lib/markup/pageContext.ts";
	import StringPageContent from "#routes/strings/[handle]/[rkey]/StringPageContent.svelte";
	import { stringPage } from "#routes/strings/[handle]/[rkey]/StringPageContent.samples.ts";

	let { data } = $props();
</script>

<Pending>
	{@const loaded = await data.page}
	<Meta
		title="{loaded.string.snippet.name} by {loaded.ownerHandle}"
		description={loaded.string.description || undefined}
		image={stringCard({
			ownerHandle: loaded.ownerHandle,
			ownerDid: loaded.ownerDid,
			filename: loaded.string.snippet.name,
			description: loaded.string.description,
			contents: loaded.preview,
			lineCount: loaded.blob.lines,
			createdAt: loaded.string.createdAt
		})}
	/>
</Pending>

{#key `${page.params.handle}/${page.params.rkey}`}
	<Skeleton data={data.page} sample={stringPage} label="Loading string" errorMessage={rethrow}>
		{#snippet children(loaded)}
			<StringPageContent
				{loaded}
				// FIXME: relative links don't resolve. a string has no ref, rkey stands in for it
				markup={repoMarkupContext(`strings/${page.params.handle}`, page.params.rkey ?? "")}
				bobbinUrl={data.publicConfig.bobbinUrl}
				initEdit={data.initEdit}
				starCount={data.starCount}
				viewerStarRkey={data.viewerStarRkey}
			/>
		{/snippet}
	</Skeleton>
{/key}
