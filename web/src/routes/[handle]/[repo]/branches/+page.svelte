<script lang="ts">
	import BranchTable from "#lib/components/repo/BranchTable.svelte";
	import Skeleton from "#lib/components/ui/Skeleton.svelte";
	import { chromeRepo } from "#lib/components/repo/RepoChrome.samples.ts";
	import { skeletonBranches } from "#lib/components/repo/BranchTable.samples.ts";
	import RoutePagination from "#lib/components/ui/RoutePagination.svelte";
	import { rethrow } from "#lib/components/ui/rethrow.svelte";
	import { joined } from "#lib/joined.ts";

	let { data } = $props();

	const listed = $derived(joined(data.repo, data.branches));
</script>

<Skeleton
	data={listed}
	sample={[chromeRepo, skeletonBranches]}
	label="Loading branches"
	errorMessage={rethrow}
>
	{#snippet children([repo, branches])}
		<BranchTable ownerHandle={repo.ownerHandle} repoName={repo.name} {branches} />
	{/snippet}
</Skeleton>

<RoutePagination page={data.page} pageCount={data.pageCount} labels class="mt-md" />
