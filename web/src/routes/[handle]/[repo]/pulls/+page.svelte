<script lang="ts">
	import PullList from "$lib/components/repo/pulls/PullList.svelte";
	import PullToolbar from "$lib/components/repo/pulls/PullToolbar.svelte";
	import TabPanel from "$lib/components/ui/TabPanel.svelte";

	let { data } = $props();
</script>

<TabPanel padded={false} class="p-4">
	<PullToolbar
		ownerHandle={data.repo.ownerHandle}
		repoName={data.repo.name}
		state={data.state}
		openCount={data.openCount}
		closedCount={data.closedCount}
		mergedCount={data.mergedCount}
	/>
</TabPanel>

<div class="mt-2">
	<PullList ownerHandle={data.repo.ownerHandle} repoName={data.repo.name} pulls={data.pulls} />
</div>
