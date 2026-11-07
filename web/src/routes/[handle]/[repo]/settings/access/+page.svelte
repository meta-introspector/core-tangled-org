<script lang="ts">
	import { refreshAll } from "$app/navigation";
	import { resolve } from "$app/paths";
	import { createAction } from "#lib/action.svelte.ts";
	import type { CollaboratorView } from "#lib/api/collaborators.ts";
	import { removeCollaborator } from "#lib/api/repoSettings.ts";
	import { agentActingAs } from "#lib/api/actAs.ts";
	import { getAuth } from "#lib/auth.svelte.ts";
	import Avatar from "#lib/components/ui/Avatar.svelte";
	import Button from "#lib/components/ui/Button.svelte";
	import ErrorAlert from "#lib/components/ui/Error.svelte";
	import Pending from "#lib/components/ui/Pending.svelte";
	import Bones from "#lib/components/ui/Bones.svelte";
	import settingsSettingspanelContentSkeletonFixture from "#lib/bones/settings-settingspanel--content-skeleton-fixture.bones.json";
	import SettingsBlock from "#lib/components/settings/SettingsBlock.svelte";
	import SettingsHeader from "#lib/components/settings/SettingsHeader.svelte";
	import SettingsList from "#lib/components/settings/SettingsList.svelte";
	import SettingsRow from "#lib/components/settings/SettingsRow.svelte";
	import UserRoundPlus from "$icon/user-round-plus";
	import UserRoundMinus from "$icon/user-round-minus";

	let { data } = $props();

	const auth = getAuth();
	const repo = $derived(data.repo);
	const base = $derived(`/${repo.ownerHandle}/${repo.name}/settings`);
	const path = (p: string) => resolve(p as "/");

	const ROLE: Record<CollaboratorView["standing"], string> = {
		owner: "Owner",
		collaborator: "Collaborator"
	};

	const remove = createAction(async (subject: string) => {
		const agent = await agentActingAs(auth.agent, data.actAs);
		if (!agent || !repo.repoDid) return;
		await removeCollaborator(agent, repo.knot, repo.repoDid, subject);
		await refreshAll();
	});
</script>

<Pending>
	{#snippet skeleton()}
		<Bones capture={settingsSettingspanelContentSkeletonFixture} />
	{/snippet}
	{@const collaborators = await data.collaborators}

	<SettingsHeader title="Access" />

	<ErrorAlert label={remove.error} />

	<SettingsBlock
		title="Collaborators"
		description={[
			"Any user added as a collaborator will be able to push commits and tags to this repository,",
			"upload releases, and workflows."
		]}
		separator
	>
		{#snippet action()}
			<Button
				data-testid="addCollaborator"
				icon={UserRoundPlus}
				href={path(`${base}/access/new`)}>Add collaborator</Button
			>
		{/snippet}

		<SettingsList>
			{#each collaborators as person (person.did)}
				<SettingsRow stack>
					{#snippet label()}
						<span class="flex min-w-0 flex-wrap items-center gap-x-xs">
							<Avatar did={person.did} handle={person.handle} size="regular" />
							<span
								data-testid="collaboratorHandle"
								data-handle={person.handle}
								data-did={person.did}
								class="min-w-0 typography-paragraph-regular wrap-anywhere text-foreground-default"
							>
								{person.handle}
							</span>
							<span class="typography-paragraph-regular text-foreground-muted">
								{ROLE[person.standing]}
							</span>
						</span>
					{/snippet}
					{#if person.standing !== "owner" && person.did !== auth.currentDid}
						<Button
							data-handle={person.handle}
							data-standing={person.standing}
							variant="destructive"
							icon={UserRoundMinus}
							loading={remove.loading && remove.args?.[0] === person.did}
							onclick={() => remove.run(person.did)}
						>
							Remove collaborator
						</Button>
					{/if}
				</SettingsRow>
			{/each}
		</SettingsList>
	</SettingsBlock>
</Pending>
