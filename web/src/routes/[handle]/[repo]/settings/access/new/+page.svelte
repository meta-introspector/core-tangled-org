<script lang="ts">
	import { goto } from "$app/navigation";
	import { resolve } from "$app/paths";
	import { createAction } from "#lib/action.svelte.ts";
	import { addCollaborator } from "#lib/api/repoSettings.ts";
	import type { ActorSuggestion } from "#lib/api/search.ts";
	import { agentActingAs } from "#lib/api/actAs.ts";
	import { getAuth } from "#lib/auth.svelte.ts";
	import Button from "#lib/components/ui/Button.svelte";
	import ActorInput from "#lib/components/ui/ActorInput.svelte";
	import ErrorAlert from "#lib/components/ui/Error.svelte";
	import DrillDown from "#lib/components/settings/DrillDown.svelte";
	import SettingsList from "#lib/components/settings/SettingsList.svelte";
	import FormRow from "#lib/components/settings/FormRow.svelte";
	import FormActions from "#lib/components/settings/FormActions.svelte";
	import Plus from "$icon/plus";
	import Cross from "$icon/cross";

	let { data } = $props();

	const auth = getAuth();
	const repo = $derived(data.repo);
	const back = $derived(`/${repo.ownerHandle}/${repo.name}/settings/access`);

	let actor = $state<ActorSuggestion>();

	const invite = createAction(async () => {
		const agent = await agentActingAs(auth.agent, data.actAs);
		if (!agent || !actor) return;
		if (!repo.repoDid) throw new Error("This repository has no DID on its knot yet.");
		await addCollaborator(agent, repo.knot, repo.repoDid, actor.did);
		await goto(resolve(back as "/"), { refreshAll: true });
	});
</script>

<DrillDown
	backLabel="Access"
	backHref={back}
	title="Add collaborator"
	description="Collaborators can push to this repository as soon as you add them."
>
	<ErrorAlert label={invite.error} />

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
		<Button href={resolve(back as "/")} icon={Cross}>Cancel</Button>
		<Button
			variant="primary"
			icon={Plus}
			disabled={actor === undefined}
			loading={invite.loading}
			onclick={invite.run}>Add</Button
		>
	</FormActions>
</DrillDown>
