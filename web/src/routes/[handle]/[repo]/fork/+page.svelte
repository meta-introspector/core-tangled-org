<script lang="ts">
	import repoRepoforkformSkeletonFixture from "#lib/bones/repo-repoforkform--skeleton-fixture.bones.json";
	import RepoForkForm from "#lib/components/repo/RepoForkForm.svelte";
	import Bones from "#lib/components/ui/Bones.svelte";
	import Pending from "#lib/components/ui/Pending.svelte";

	let { data } = $props();
</script>

<Pending>
	{#snippet skeleton()}
		<Bones capture={repoRepoforkformSkeletonFixture} />
	{/snippet}
	{@const repo = await data.repo}
	<RepoForkForm
		{repo}
		bobbinUrl={data.publicConfig.bobbinUrl}
		delegationDid={data.publicConfig.delegationDid}
	/>
</Pending>
