<script lang="ts">
	import { page } from "$app/state";
	import Bones from "$lib/components/ui/Bones.svelte";
	import Pending from "$lib/components/ui/Pending.svelte";
	import stringViewCode from "$lib/bones/strings-stringview--code-file.bones.json";
	import StringPageContent from "$routes/strings/[handle]/[rkey]/StringPageContent.svelte";

	let { data } = $props();
</script>

{#key `${page.params.handle}/${page.params.rkey}`}
	<Pending>
		{#snippet skeleton()}
			<div class="mx-auto w-full max-w-page py-xl">
				<Bones capture={stringViewCode} />
			</div>
		{/snippet}
		<StringPageContent
			loaded={await data.page}
			markup={data.markup}
			bobbinUrl={data.publicConfig.bobbinUrl}
			initEdit={data.initEdit}
			starCount={data.starCount}
			viewerStarRkey={data.viewerStarRkey}
		/>
	</Pending>
{/key}
