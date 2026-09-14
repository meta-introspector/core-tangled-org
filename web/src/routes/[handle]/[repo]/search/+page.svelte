<script lang="ts">
	import CodeSearchView from "$lib/components/search/CodeSearchView.svelte";
	import Pending from "$lib/components/ui/Pending.svelte";

	let { data } = $props();
</script>

<Pending>
	{@const repo = await data.repo}
	<CodeSearchView
		query={data.query}
		repo={{
			ownerHandle: repo.ownerHandle,
			repoName: repo.name,
			repoDid: repo.repoDid
		}}
	/>
</Pending>
