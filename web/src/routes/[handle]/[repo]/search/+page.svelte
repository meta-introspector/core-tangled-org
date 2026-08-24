<script lang="ts">
	import RepoCodeSearch from "$lib/components/search/RepoCodeSearch.svelte";
	import Pending from "$lib/components/ui/Pending.svelte";

	let { data } = $props();
</script>

<Pending>
	{@const repo = await data.repo}
	<RepoCodeSearch
		ownerHandle={repo.ownerHandle}
		repoName={repo.name}
		repoDid={repo.repoDid}
		query={data.query}
	/>
</Pending>
