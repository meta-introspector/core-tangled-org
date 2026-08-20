<script lang="ts">
	import { goto } from "$app/navigation";
	import { resolve } from "$app/paths";
	import BranchTable from "$lib/components/repo/BranchTable.svelte";
	import Pagination from "$lib/components/ui/Pagination.svelte";
	import Pending from "$lib/components/ui/Pending.svelte";

	let { data } = $props();

	const changePage = (page: number) => {
		void Promise.resolve(data.repo).then((repo) => {
			void goto(
				resolve(
					`/${repo.ownerHandle}/${repo.name}/branches${page > 1 ? `?page=${page}` : ""}` as "/"
				)
			);
		});
	};
</script>

<Pending>
	{@const repo = await data.repo}
	<BranchTable
		ownerHandle={repo.ownerHandle}
		repoName={repo.name}
		branches={await data.branches}
	/>
</Pending>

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
