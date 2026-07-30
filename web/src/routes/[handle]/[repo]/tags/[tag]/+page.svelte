<script lang="ts">
	import TagCard from "$lib/components/repo/TagCard.svelte";

	let { data } = $props();
</script>

<section class="rounded bg-background-default px-6 py-4">
	<div class="flex flex-col py-2">
		<TagCard ownerHandle={data.repo.ownerHandle} repoName={data.repo.name} tag={data.tag} />
	</div>
</section>
