<script lang="ts">
	import PullList from "$lib/components/repo/pulls/PullList.svelte";
	import PullToolbar from "$lib/components/repo/pulls/PullToolbar.svelte";
	import Pending from "$lib/components/ui/Pending.svelte";
	import Bones from "$lib/components/ui/Bones.svelte";
	import repoPullsPulllistSkeletonFixture from "$lib/bones/repo-pulls-pulllist--skeleton-fixture.bones.json";
	import repoPullsPulltoolbarSkeletonFixture from "$lib/bones/repo-pulls-pulltoolbar--skeleton-fixture.bones.json";
	import TabPanel from "$lib/components/ui/TabPanel.svelte";

	let { data } = $props();
</script>

<Pending>
	{#snippet skeleton()}
		<TabPanel padded={false} class="p-4">
			<Bones capture={repoPullsPulltoolbarSkeletonFixture} />
		</TabPanel>
		<div class="mt-2">
			<Bones capture={repoPullsPulllistSkeletonFixture} />
		</div>
	{/snippet}
	<!-- an await here suspends the whole navigation, so the awaits live below the boundary -->
	{@const repo = await data.repo}
	<TabPanel padded={false} class="p-4">
		<PullToolbar
			ownerHandle={repo.ownerHandle}
			repoName={repo.name}
			state={data.state}
			openCount={data.openCount}
			closedCount={data.closedCount}
			mergedCount={data.mergedCount}
		/>
	</TabPanel>

	<div class="mt-2">
		<Pending>
			{#snippet skeleton()}
				<Bones capture={repoPullsPulllistSkeletonFixture} />
			{/snippet}
			<PullList
				ownerHandle={repo.ownerHandle}
				repoName={repo.name}
				pulls={await data.pulls}
			/>
		</Pending>
	</div>
</Pending>
