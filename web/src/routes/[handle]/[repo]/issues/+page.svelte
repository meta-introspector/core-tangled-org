<script lang="ts">
	import IssueList from "$lib/components/repo/issues/IssueList.svelte";
	import IssueToolbar from "$lib/components/repo/issues/IssueToolbar.svelte";
	import Pending from "$lib/components/ui/Pending.svelte";
	import TabPanel from "$lib/components/ui/TabPanel.svelte";

	let { data } = $props();
</script>

<Pending>
	<!-- an await here suspends the whole navigation, so the awaits live below the boundary -->
	{@const repo = await data.repo}
	<TabPanel padded={false} class="p-4">
		<IssueToolbar
			ownerHandle={repo.ownerHandle}
			repoName={repo.name}
			state={data.state}
			openCount={data.openCount}
			closedCount={data.closedCount}
		/>
	</TabPanel>

	<div class="mt-2">
		<Pending>
			<IssueList
				ownerHandle={repo.ownerHandle}
				repoName={repo.name}
				issues={await data.issues}
			/>
		</Pending>
	</div>
</Pending>
