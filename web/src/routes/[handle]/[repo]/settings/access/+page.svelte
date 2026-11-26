<script lang="ts">
	import { refreshAll } from "$app/navigation";
	import { resolve } from "$app/paths";
	import { createAction } from "#lib/action.svelte.ts";
	import type { CollaboratorView } from "#lib/api/collaborators.ts";
	import { addCollaborator, removeCollaborator } from "#lib/api/repoSettings.ts";
	import { agentActingAs } from "#lib/api/actAs.ts";
	import { pluralize } from "#lib/format.ts";
	import { getAuth } from "#lib/auth.svelte.ts";
	import { orgMembersOf } from "#lib/repoOrgMembers.svelte.ts";
	import Avatar from "#lib/components/ui/Avatar.svelte";
	import Button from "#lib/components/ui/Button.svelte";
	import ErrorAlert from "#lib/components/ui/Error.svelte";
	import Pending from "#lib/components/ui/Pending.svelte";
	import Tag from "#lib/components/ui/Tag.svelte";
	import Tooltip from "#lib/components/ui/Tooltip.svelte";
	import User from "#lib/components/ui/User.svelte";
	import Bones from "#lib/components/ui/Bones.svelte";
	import settingsSettingspanelContentSkeletonFixture from "#lib/bones/settings-settingspanel--content-skeleton-fixture.bones.json";
	import SettingsBlock from "#lib/components/settings/SettingsBlock.svelte";
	import SettingsHeader from "#lib/components/settings/SettingsHeader.svelte";
	import SettingsList from "#lib/components/settings/SettingsList.svelte";
	import SettingsRow from "#lib/components/settings/SettingsRow.svelte";
	import UserRoundPlus from "$icon/user-round-plus";
	import UserRoundMinus from "$icon/user-round-minus";
	import TriangleAlert from "$icon/triangle-alert";

	let { data } = $props();

	const auth = getAuth();
	const repo = $derived(data.repo);
	const base = $derived(`/${repo.ownerHandle}/${repo.name}/settings`);
	const path = (p: string) => resolve(p as "/");

	const ROLE: Record<CollaboratorView["standing"], string> = {
		owner: "Owner",
		collaborator: "Collaborator"
	};

	const org = orgMembersOf(() => repo, auth);

	const remove = createAction(async (subject: string) => {
		const agent = await agentActingAs(auth.agent, data.actAs);
		if (!agent || !repo.repoDid) return;
		await removeCollaborator(agent, repo.knot, repo.repoDid, subject);
		await refreshAll();
	});
	const grant = createAction(async (subject: string) => {
		const agent = await agentActingAs(auth.agent, data.actAs);
		if (!agent || !repo.repoDid) return;
		await addCollaborator(agent, repo.knot, repo.repoDid, subject);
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
	<ErrorAlert label={grant.error} />
	{#if org.orgDid && !org.members.loading && org.members.data === undefined}
		<ErrorAlert label="Couldn't load the organization's members." />
	{:else if org.members.data}
		{@const withoutGrant = org.members.data.members.filter(
			(member) =>
				member.role !== "owner" &&
				!collaborators.some((person) => person.did === member.did)
		)}
		{#if withoutGrant.length > 0}
			<div
				class="flex flex-wrap items-center gap-xs typography-paragraph-small text-foreground-muted"
			>
				<span>
					{pluralize(withoutGrant.length, "member doesn't have", "members don't have")} access to this git repo:
				</span>
				{#each withoutGrant as member (member.did)}
					<span class="flex items-center gap-xs">
						<User did={member.did} handle={member.handle} size="small" />
						{#if !member.handle}
							<span>{member.did}</span>
						{/if}
						<Button
							size="small"
							icon={UserRoundPlus}
							loading={grant.loading && grant.args?.[0] === member.did}
							onclick={() => grant.run(member.did)}
						>
							Add
						</Button>
					</span>
				{/each}
			</div>
		{/if}
	{/if}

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
							{#if person.standing !== "owner" && org.memberDids && !org.memberDids.has(person.did)}
								<Tooltip
									content="{person.handle} isn't a member of this organization, but they're able to do git operations on this git repository."
								>
									<Tag color="warning" icon={TriangleAlert}
										>Not in organization</Tag
									>
								</Tooltip>
							{/if}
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
