<script lang="ts">
	import Skeleton from "#lib/components/ui/Skeleton.svelte";
	import RepoForkForm from "#lib/components/repo/RepoForkForm.svelte";
	import { repo as sampleRepo } from "#lib/components/repo/RepoForkForm.samples.ts";
	import Pending from "#lib/components/ui/Pending.svelte";

	let { data } = $props();
</script>

<Pending>
	{#snippet skeleton()}
		<Skeleton loading>
			<RepoForkForm
				repo={sampleRepo}
				bobbinUrl={data.publicConfig.bobbinUrl}
				delegationDid={data.publicConfig.delegationDid}
			/>
		</Skeleton>
	{/snippet}
	{@const repo = await data.repo}
	<RepoForkForm
		{repo}
		bobbinUrl={data.publicConfig.bobbinUrl}
		delegationDid={data.publicConfig.delegationDid}
	/>
</Pending>
