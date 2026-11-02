<script lang="ts">
	import SettingsSkeleton from "#lib/components/settings/SettingsSkeleton.svelte";
	import RepoGeneralForm from "#lib/components/settings/RepoGeneralForm.svelte";
	import Pending from "#lib/components/ui/Pending.svelte";

	let { data } = $props();
</script>

<Pending>
	{#snippet skeleton()}
		<SettingsSkeleton />
	{/snippet}
	<!-- an await here suspends the whole navigation, so the awaits live below the boundary -->
	{@const labels = await data.labels}
	{@const branches = await data.branches}
	{#key data.record.cid}
		<RepoGeneralForm
			repo={data.repo}
			record={data.record}
			{branches}
			{labels}
			owner={data.access.canAdminister}
			bobbinUrl={data.publicConfig.bobbinUrl}
			actAs={data.actAs}
		/>
	{/key}
</Pending>
