<script lang="ts">
	import { page } from "$app/state";
	import TagCard from "$lib/components/repo/TagCard.svelte";
	import Bones from "$lib/components/ui/Bones.svelte";
	import tagList from "$lib/bones/repo-taglist--skeleton-fixture.bones.json";
	import RoutePagination from "$lib/components/ui/RoutePagination.svelte";
	import Pending from "$lib/components/ui/Pending.svelte";
	import Card from "$lib/components/ui/Card.svelte";

	let { data } = $props();
</script>

<Pending key={page.url.search}>
	{#snippet skeleton()}
		<Bones capture={tagList} />
	{/snippet}
	{@const repo = await data.repo}
	{@const tags = await data.tags}
	<Card class="flex flex-col gap-md">
		{#each tags as tag (tag.name)}
			<TagCard ownerHandle={repo.ownerHandle} repoName={repo.name} {tag} />
		{/each}
	</Card>
</Pending>

<RoutePagination page={data.page} pageCount={data.pageCount} labels class="gap-lg" />
