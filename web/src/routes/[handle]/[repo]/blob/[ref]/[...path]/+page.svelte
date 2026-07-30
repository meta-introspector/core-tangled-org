<script lang="ts">
	import BlobView from "$lib/components/repo/BlobView.svelte";

	let { data } = $props();

	const repo = $derived(data.repo);
</script>

<BlobView
	ownerHandle={repo.ownerHandle}
	repoName={repo.name}
	blob={data}
	prerenderedHTML={data.prerenderedHTML}
/>
