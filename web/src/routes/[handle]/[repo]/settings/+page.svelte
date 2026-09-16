<script lang="ts">
	import RepoGeneralForm from "$lib/components/settings/RepoGeneralForm.svelte";

	let { data } = $props();
</script>

{#if true}
	<!-- an await here suspends the whole navigation, so the awaits live below the boundary -->
	{@const labels = await data.labels}
	{@const branches = await data.branches}
	{@const defaultBranch = await data.defaultBranch}
	{#key data.record.cid}
		<RepoGeneralForm
			repo={data.repo}
			record={data.record}
			{defaultBranch}
			{branches}
			{labels}
			owner={data.access.canAdminister}
			bobbinUrl={data.publicConfig.bobbinUrl}
		/>
	{/key}
{/if}
