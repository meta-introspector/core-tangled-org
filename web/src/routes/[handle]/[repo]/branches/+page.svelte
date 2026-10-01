<script lang="ts">
	import { page } from "$app/state";
	import BranchTable from "$lib/components/repo/BranchTable.svelte";
	import Bones from "$lib/components/ui/Bones.svelte";
	import repoBranchtableSkeletonFixture from "$lib/bones/repo-branchtable--skeleton-fixture.bones.json";
	import RoutePagination from "$lib/components/ui/RoutePagination.svelte";
	import Pending from "$lib/components/ui/Pending.svelte";

	let { data } = $props();
</script>

<Pending key={page.url.search}>
	{#snippet skeleton()}
		<Bones capture={repoBranchtableSkeletonFixture} />
	{/snippet}
	{@const repo = await data.repo}
	<BranchTable
		ownerHandle={repo.ownerHandle}
		repoName={repo.name}
		branches={await data.branches}
	/>
</Pending>

<RoutePagination page={data.page} pageCount={data.pageCount} labels class="gap-lg" />
