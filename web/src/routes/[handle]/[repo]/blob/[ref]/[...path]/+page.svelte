<script lang="ts">
	import BlobView from "$lib/components/repo/BlobView.svelte";
	import Pending from "$lib/components/ui/Pending.svelte";

	let { data } = $props();
</script>

<Pending>
	{@const repo = await data.repo}
	{@const blob = await data.blob}
	<BlobView
		ownerHandle={repo.ownerHandle}
		repoName={repo.name}
		{blob}
		prerenderedHTML={blob.prerenderedHTML}
	/>
</Pending>
