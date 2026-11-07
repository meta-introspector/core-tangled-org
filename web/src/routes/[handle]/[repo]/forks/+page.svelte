<script lang="ts">
	import { page } from "$app/state";
	import ForkList from "#lib/components/repo/ForkList.svelte";
	import Bones from "#lib/components/ui/Bones.svelte";
	import EmptyState from "#lib/components/ui/EmptyState.svelte";
	import ListPanel from "#lib/components/ui/ListPanel.svelte";
	import Pending from "#lib/components/ui/Pending.svelte";
	import RoutePagination from "#lib/components/ui/RoutePagination.svelte";
	import bonesForkListSkeletonFixture from "#lib/bones/bones-forklist--skeleton-fixture.bones.json";

	let { data } = $props();
</script>

<ListPanel>
	<Pending key={page.url.search}>
		{#snippet skeleton()}
			<Bones capture={bonesForkListSkeletonFixture} />
		{/snippet}
		{@const forks = await data.forks}
		{#if forks.length === 0}
			<EmptyState message="No forks yet." border={false} />
		{:else}
			<ForkList {forks} />
		{/if}
	</Pending>

	<RoutePagination page={data.page} pageCount={data.pageCount} class="p-sm" />
</ListPanel>
