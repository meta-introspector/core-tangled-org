<script lang="ts">
	import { goto } from "$app/navigation";
	import { resolve } from "$app/paths";
	import TagCard from "$lib/components/repo/TagCard.svelte";
	import Bones from "$lib/components/ui/Bones.svelte";
	import tagList from "$lib/bones/repo-taglist--skeleton-fixture.bones.json";
	import Pagination from "$lib/components/ui/Pagination.svelte";
	import Pending from "$lib/components/ui/Pending.svelte";
	import TabPanel from "$lib/components/ui/TabPanel.svelte";

	let { data } = $props();

	const changePage = (page: number) => {
		void Promise.resolve(data.repo).then((repo) => {
			void goto(
				resolve(
					`/${repo.ownerHandle}/${repo.name}/tags${page > 1 ? `?page=${page}` : ""}` as "/"
				)
			);
		});
	};
</script>

<TabPanel>
	<h2 class="mb-4 typography-paragraph-regular font-bold">Tags</h2>
	<Pending>
		{#snippet skeleton()}
			<Bones capture={tagList} />
		{/snippet}
		{@const repo = await data.repo}
		<div class="flex flex-col gap-12 py-2 md:gap-0">
			{#each await data.tags as tag (tag.name)}
				<TagCard ownerHandle={repo.ownerHandle} repoName={repo.name} {tag} />
			{:else}
				<p class="p-4 text-center text-foreground-subtle">
					This repository does not contain any tags.
				</p>
			{/each}
		</div>
	</Pending>
</TabPanel>

<Pending>
	{@const pageCount = await data.pageCount}
	{#if pageCount > 1}
		<div class="mt-4 flex justify-center">
			<Pagination
				page={data.page}
				total={pageCount}
				labels
				onchange={changePage}
				class="gap-5"
			/>
		</div>
	{/if}
</Pending>
