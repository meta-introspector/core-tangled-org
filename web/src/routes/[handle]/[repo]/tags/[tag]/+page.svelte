<script lang="ts">
	import TagCard from "$lib/components/repo/TagCard.svelte";
	import Pending from "$lib/components/ui/Pending.svelte";

	let { data } = $props();
</script>

<section class="rounded bg-background-default px-6 py-4">
	<Pending>
		{@const repo = await data.repo}
		<div class="flex flex-col py-2">
			<TagCard ownerHandle={repo.ownerHandle} repoName={repo.name} tag={await data.tag} />
		</div>
	</Pending>
</section>
