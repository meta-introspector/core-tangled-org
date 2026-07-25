<script lang="ts">
	import RepoIndexView from "$lib/components/repo/RepoIndexView.svelte";

	let { data } = $props();
</script>

<RepoIndexView repo={data.repo} {data} bobbinUrl={data.publicConfig.bobbinUrl} />
