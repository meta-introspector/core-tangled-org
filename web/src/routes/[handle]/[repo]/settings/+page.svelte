<script lang="ts">
	import Skeleton from "#lib/components/ui/Skeleton.svelte";
	import RepoGeneralForm from "#lib/components/settings/RepoGeneralForm.svelte";
	import { rethrow } from "#lib/components/ui/rethrow.svelte";
	import { joined } from "#lib/joined.ts";

	let { data } = $props();

	const form = $derived(joined(data.labels, data.branches));
</script>

<Skeleton data={form} sample={[[], []]} label="Loading settings" errorMessage={rethrow}>
	{#snippet children([labels, branches])}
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
	{/snippet}
</Skeleton>
