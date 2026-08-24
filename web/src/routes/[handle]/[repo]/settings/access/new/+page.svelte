<script lang="ts">
	import { goto } from "$app/navigation";
	import { resolve } from "$app/paths";
	import Button from "$lib/components/ui/Button.svelte";
	import ActorInput from "$lib/components/ui/ActorInput.svelte";
	import Pending from "$lib/components/ui/Pending.svelte";
	import Bones from "$lib/components/ui/Bones.svelte";
	import settingsSettingspanelContentSkeletonFixture from "$lib/bones/settings-settingspanel--content-skeleton-fixture.bones.json";
	import DrillDown from "$lib/components/settings/DrillDown.svelte";
	import SettingsList from "$lib/components/settings/SettingsList.svelte";
	import FormRow from "$lib/components/settings/FormRow.svelte";
	import FormActions from "$lib/components/settings/FormActions.svelte";
	import Plus from "$icon/plus";
	import X from "$icon/x";

	import type { ActorSuggestion } from "$lib/api/search";
	let { data } = $props();

	let actor = $state<ActorSuggestion>();
	const valid = $derived(actor !== undefined);

	// mocked — collaborator management is not wired up yet
	const submit = () => {
		void Promise.resolve(data.repo).then((repo) => {
			void goto(resolve(`/${repo.ownerHandle}/${repo.name}/settings/access` as "/"));
		});
	};
</script>

<Pending>
	{#snippet skeleton()}
		<Bones capture={settingsSettingspanelContentSkeletonFixture} />
	{/snippet}
	<!-- an await here suspends the whole navigation, so the awaits live below the boundary -->
	{@const repo = await data.repo}
	{@const back = `/${repo.ownerHandle}/${repo.name}/settings/access`}
	<DrillDown
		backLabel="Access"
		backHref={back}
		title="Add collaborator"
		description="Collaborators can push to this repository."
	>
		<SettingsList padding="small">
			<FormRow label="User" for="collaborator">
				<ActorInput
					id="collaborator"
					bobbinUrl={data.publicConfig.bobbinUrl}
					bind:selected={actor}
					placeholder="user.tngl.sh"
				/>
			</FormRow>
		</SettingsList>

		<FormActions>
			<Button href={resolve(back as "/")} icon={X}>Cancel</Button>
			<Button variant="primary" icon={Plus} disabled={!valid} onclick={submit}>Add</Button>
		</FormActions>
	</DrillDown>
</Pending>
