<script lang="ts">
	import TagCard from "$lib/components/repo/TagCard.svelte";
	import Bones from "$lib/components/ui/Bones.svelte";
	import tagList from "$lib/bones/repo-taglist--skeleton-fixture.bones.json";
	import RoutePagination from "$lib/components/ui/RoutePagination.svelte";
	import Pending from "$lib/components/ui/Pending.svelte";
	import TabPanel from "$lib/components/ui/TabPanel.svelte";

	let { data } = $props();
</script>

<Pending>
	{#snippet skeleton()}
		<Bones capture={tagList} />
	{/snippet}
	{@const repo = await data.repo}
	{@const tags = await data.tags}
	<TabPanel class="flex flex-col gap-4">
		{#each tags as tag (tag.name)}
			<TagCard ownerHandle={repo.ownerHandle} repoName={repo.name} {tag} />
		{/each}
	</TabPanel>
</Pending>

<RoutePagination page={data.page} pageCount={data.pageCount} labels class="gap-5" />
