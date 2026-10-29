<script lang="ts">
	import CompareView from "#lib/components/repo/CompareView.svelte";
	import Pending from "#lib/components/ui/Pending.svelte";

	let { data } = $props();
</script>

<Pending>
	{@const repo = await data.repo}
	<CompareView {repo} bobbinUrl={data.publicConfig.bobbinUrl} compare={await data.compare} />
</Pending>
