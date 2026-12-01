<script lang="ts">
	import { hasPrivateRepos } from "#lib/featurePreviews.ts";
	import RepoGeneralForm from "#lib/components/settings/RepoGeneralForm.svelte";
	import Pending from "#lib/components/ui/Pending.svelte";
	import Bones from "#lib/components/ui/Bones.svelte";
	import settingsSettingspanelContentSkeletonFixture from "#lib/bones/settings-settingspanel--content-skeleton-fixture.bones.json";

	let { data } = $props();
</script>

<Pending>
	{#snippet skeleton()}
		<Bones capture={settingsSettingspanelContentSkeletonFixture} />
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
			delegationDid={data.publicConfig.delegationDid}
			privateReposPreview={hasPrivateRepos(data)}
		/>
	{/key}
</Pending>
