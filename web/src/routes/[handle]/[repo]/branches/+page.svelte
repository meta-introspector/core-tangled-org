<script lang="ts">
	import { page } from "$app/state";
	import BranchTable from "#lib/components/repo/BranchTable.svelte";
	import { Skeleton } from "skullet/svelte";
	import { skeletonBranches } from "#lib/components/repo/BranchTable.samples.ts";
	import RoutePagination from "#lib/components/ui/RoutePagination.svelte";
	import Pending from "#lib/components/ui/Pending.svelte";

	let { data } = $props();
</script>

<Pending key={page.url.search}>
	{#snippet skeleton()}
		<Skeleton loading>
			<BranchTable ownerHandle="" repoName="" branches={skeletonBranches} />
		</Skeleton>
	{/snippet}
	{@const repo = await data.repo}
	<BranchTable
		ownerHandle={repo.ownerHandle}
		repoName={repo.name}
		branches={await data.branches}
	/>
</Pending>

<RoutePagination page={data.page} pageCount={data.pageCount} labels class="mt-md" />
