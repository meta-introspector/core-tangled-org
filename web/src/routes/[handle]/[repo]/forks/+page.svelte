<script lang="ts">
	import { page } from "$app/state";
	import GitFork from "$icon/git-fork";
	import PanelHeader from "#lib/components/repo/PanelHeader.svelte";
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
		<h2 class="p-md">
			<PanelHeader title="Forks" icon={GitFork} count={await data.total} />
		</h2>
		{#if forks.length === 0}
			<EmptyState
				message="No forks yet."
				border={false}
				class="border-t border-border-default"
			/>
		{:else}
			<ForkList {forks} class="border-t border-border-default" />
		{/if}
	</Pending>

	<RoutePagination page={data.page} pageCount={data.pageCount} class="p-sm" />
</ListPanel>
