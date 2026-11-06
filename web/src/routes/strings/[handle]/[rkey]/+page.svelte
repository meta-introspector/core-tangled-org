<script lang="ts">
	import { page } from "$app/state";
	import Bones from "#lib/components/ui/Bones.svelte";
	import Pending from "#lib/components/ui/Pending.svelte";
	import stringViewCode from "#lib/bones/strings-stringview--code-file.bones.json";
	import StringPageContent from "#routes/strings/[handle]/[rkey]/StringPageContent.svelte";
	import { repoMarkupContext } from "#lib/markup/pageContext.ts";

	let { data } = $props();
</script>

{#key `${page.params.handle}/${page.params.rkey}`}
	<Pending>
		{#snippet skeleton()}
			<div class="mx-auto w-full max-w-page py-xl desktop:max-w-hero">
				<Bones capture={stringViewCode} />
			</div>
		{/snippet}
		<StringPageContent
			loaded={await data.page}
			// FIXME: relative links don't resolve. a string has no ref, rkey stands in for it
			markup={repoMarkupContext(`strings/${page.params.handle}`, page.params.rkey ?? "")}
			bobbinUrl={data.publicConfig.bobbinUrl}
			initEdit={data.initEdit}
			starCount={data.starCount}
			viewerStarRkey={data.viewerStarRkey}
		/>
	</Pending>
{/key}
