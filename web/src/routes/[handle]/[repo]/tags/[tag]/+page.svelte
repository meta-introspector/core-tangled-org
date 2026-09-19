<script lang="ts">
	import TagCard from "$lib/components/repo/TagCard.svelte";
	import Bones from "$lib/components/ui/Bones.svelte";
	import tagCard from "$lib/bones/repo-tagcard--annotated.bones.json";
	import Pending from "$lib/components/ui/Pending.svelte";

	let { data } = $props();
</script>

<section class="rounded-sm bg-background-default px-xl py-md">
	<Pending>
		{#snippet skeleton()}
			<Bones capture={tagCard} />
		{/snippet}
		{@const repo = await data.repo}
		<div class="flex flex-col py-xs">
			<TagCard ownerHandle={repo.ownerHandle} repoName={repo.name} tag={await data.tag} />
		</div>
	</Pending>
</section>
