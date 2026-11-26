<script lang="ts">
	import { goto } from "$app/navigation";
	import { resolve } from "$app/paths";
	import { createAction } from "#lib/action.svelte.ts";
	import { addCollaborator } from "#lib/api/repoSettings.ts";
	import type { ActorSuggestion } from "#lib/api/search.ts";
	import { agentActingAs } from "#lib/api/actAs.ts";
	import { getAuth } from "#lib/auth.svelte.ts";
	import { orgMembersOf } from "#lib/repoOrgMembers.svelte.ts";
	import Button from "#lib/components/ui/Button.svelte";
	import ActorInput from "#lib/components/ui/ActorInput.svelte";
	import ErrorAlert from "#lib/components/ui/Error.svelte";
	import Tag from "#lib/components/ui/Tag.svelte";
	import Tooltip from "#lib/components/ui/Tooltip.svelte";
	import DrillDown from "#lib/components/settings/DrillDown.svelte";
	import SettingsList from "#lib/components/settings/SettingsList.svelte";
	import FormRow from "#lib/components/settings/FormRow.svelte";
	import FormActions from "#lib/components/settings/FormActions.svelte";
	import Plus from "$icon/plus";
	import X from "$icon/x";
	import TriangleAlert from "$icon/triangle-alert";

	let { data } = $props();

	const auth = getAuth();
	const repo = $derived(data.repo);
	const back = $derived(`/${repo.ownerHandle}/${repo.name}/settings/access`);

	const org = orgMembersOf(() => repo, auth);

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

	{#if org.orgDid && org.memberDids && actor && !org.memberDids.has(actor.did)}
		<p
			class="mt-md flex items-center justify-end gap-xs typography-paragraph-small text-foreground-warning"
		>
			<Tooltip
				content="{actor.handle} isn't a member of this organization but they're about to do git operations on this repository specifically."
			>
				<Tag color="warning" icon={TriangleAlert}>Not in organization</Tag>
			</Tooltip>
			<span>
				{actor.handle} can push to this repository, but isn't a member of this organization.
			</span>
		</p>
	{/if}

	<FormActions>
		<Button href={resolve(back as "/")} icon={X}>Cancel</Button>
		<Button
			variant="primary"
			icon={Plus}
			disabled={actor === undefined}
			loading={invite.loading}
			onclick={invite.run}>Add</Button
		>
	</FormActions>
</DrillDown>
