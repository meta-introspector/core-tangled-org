<script lang="ts">
	import { profileIdentifier } from "#lib/api/identity.ts";
	import type { Did, Handle } from "@atcute/lexicons/syntax";
	import { goto } from "$app/navigation";
	import { resolve } from "$app/paths";
	import { page } from "$app/state";
	import { createAction, createLoad } from "#lib/action.svelte.ts";
	import { getOrCreateDelegatedSession } from "#lib/api/actAs.ts";
	import { createBobbinClient } from "#lib/api/client.ts";
	import { leaveOrganization, leftoverCollaboratorMessage } from "#lib/api/organizations.ts";
	import {
		listOrganizationMembers,
		removeOrganizationMember,
		type OrganizationMember,
		type OrganizationMemberList
	} from "#lib/api/orgMembers.ts";
	import { orgPdsSupportsDelegation } from "#lib/api/orgPds.ts";
	import {
		deleteAllMemberRecords,
		MEMBERSHIP_ROLE_LABELS,
		reconcileMemberRecords
	} from "#lib/api/membership.ts";
	import { didOf } from "#lib/api/syntax.ts";
	import { getAuth } from "#lib/auth.svelte.ts";
	import { guardUnsavedChanges } from "#lib/unsavedChanges.ts";
	import settingsSettingspanelContentSkeletonFixture from "#lib/bones/settings-settingspanel--content-skeleton-fixture.bones.json";
	import Bones from "#lib/components/ui/Bones.svelte";
	import Button from "#lib/components/ui/Button.svelte";
	import ConfirmModal from "#lib/components/ui/ConfirmModal.svelte";
	import Checkbox from "#lib/components/ui/Checkbox.svelte";
	import DropdownItem from "#lib/components/ui/DropdownItem.svelte";
	import ErrorAlert from "#lib/components/ui/Error.svelte";
	import Modal from "#lib/components/ui/Modal.svelte";
	import MoreMenu from "#lib/components/ui/MoreMenu.svelte";
	import Toggle from "#lib/components/ui/Toggle.svelte";
	import User from "#lib/components/ui/User.svelte";
	import SettingsEmpty from "#lib/components/settings/SettingsEmpty.svelte";
	import SettingsHeader from "#lib/components/settings/SettingsHeader.svelte";
	import SettingsToolbar from "#lib/components/settings/SettingsToolbar.svelte";
	import SettingsList from "#lib/components/settings/SettingsList.svelte";
	import SettingsRow from "#lib/components/settings/SettingsRow.svelte";
	import SettingsSaveBar from "#lib/components/settings/SettingsSaveBar.svelte";
	import DocsButton from "#lib/components/settings/DocsButton.svelte";
	import LogOut from "$icon/log-out";
	import Plus from "$icon/plus";
	import Trash from "$icon/trash-2";

	interface Props {
		handle: Handle;
		did: Did;
	}

	let { handle, did }: Props = $props();
	const addHref = $derived(
		resolve(`/${profileIdentifier(handle, did)}?tab=settings&section=invite` as "/")
	);

	const auth = getAuth();
	const delegationDid = $derived(page.data.publicConfig?.delegationDid);
	const serviceDid = $derived(delegationDid ? didOf(delegationDid) : undefined);

	const members = createLoad(async (): Promise<OrganizationMemberList> => {
		const agent = auth.agent;
		if (!agent) return { members: [], controllers: [], published: false };
		return listOrganizationMembers(agent, did);
	});

	const delegating = createLoad(async () => {
		if (!auth.agent) return true;
		return orgPdsSupportsDelegation(did);
	});

	const remove = createAction(
		async (member: OrganizationMember, revoke: boolean): Promise<string | null> => {
			const agent = auth.agent;
			if (!agent) return null;
			const { failedCollaborations, recordDeleted } = await removeOrganizationMember(
				agent,
				createBobbinClient({ serviceUrl: auth.bobbinUrl }),
				did,
				handle,
				member.did,
				revoke
			);
			members.update((list) => ({
				...list,
				members: list.members.filter((candidate) => candidate.did !== member.did)
			}));
			const warnings: string[] = [];
			if (!recordDeleted)
				warnings.push(
					`${nameOf(member)} doesn't act on behalf of this organization anymore, but they may still be listed publicly. Please try removing them again.`
				);
			if (failedCollaborations.length > 0)
				warnings.push(
					`${nameOf(member)} isn't a member anymore, but couldn't be removed from being collaborator on ${failedCollaborations.map((repo) => repo.name).join(", ")}. Please remove them from the access settings of each repository.`
				);
			return warnings.length === 0 ? null : warnings.join(" ");
		}
	);

	const leave = createAction(async () => {
		const agent = auth.agent;
		if (!agent) return;
		const { stillOn } = await leaveOrganization(
			agent,
			createBobbinClient({ serviceUrl: auth.bobbinUrl }),
			did,
			handle,
			serviceDid
		);
		if (stillOn.length > 0) throw new Error(leftoverCollaboratorMessage(handle, stillOn));
		await goto(resolve("/settings/organizations"));
	});

	let leaveConfirmOpen = $state(false);

	const viewerIsOwner = $derived(
		auth.currentDid === did ||
			(members.data?.members ?? []).some(
				(member) => member.did === auth.currentDid && member.role === "owner"
			)
	);

	const nameOf = (member: OrganizationMember) => member.handle ?? member.did;
	const published = $derived(members.data?.published ?? false);
	const publishedKnown = $derived(members.data?.published !== undefined);
	let pendingPublished = $state(false);
	let publishConfirmOpen = $state(false);
	$effect(() => {
		if (!publishConfirmOpen) pendingPublished = published;
	});
	const dirty = $derived(pendingPublished !== published);
	guardUnsavedChanges(() => dirty);
	const saveVisibility = () => {
		if (pendingPublished) publishConfirmOpen = true;
		else void visibility.run(false);
	};
	const publishSelected = async () => {
		await visibility.run(true);
		if (!visibility.error) publishConfirmOpen = false;
	};

	const visibility = createAction(async (on: boolean) => {
		const agent = auth.agent;
		if (!agent) return;
		const orgAgent = await getOrCreateDelegatedSession(agent, did);
		try {
			if (on)
				await reconcileMemberRecords(
					orgAgent,
					members.data?.controllers ?? [],
					createBobbinClient({ serviceUrl: auth.bobbinUrl })
				);
			else await deleteAllMemberRecords(orgAgent);
		} finally {
			await members.run();
		}
	});
	const publicMembersDescription = $derived(
		published
			? "Members are listed publicly on the organization's page. Turning this off will remove the public list; however the members will retain access."
			: "List this organization's members publicly. Turning this on will publish the member list visibly to the world."
	);

	let removeConfirmOpen = $state(false);
	let memberPendingRemoval = $state<OrganizationMember | null>(null);
	let keepCollaborations = $state(false);

	const removalDescription = $derived(
		memberPendingRemoval
			? `${nameOf(memberPendingRemoval)} will no longer be able to act on behalf of this organization, ${
					keepCollaborations
						? "but will still have collaborator access on the org's repositories"
						: "and collaborator access on the org's repositories will be removed"
				}.`
			: undefined
	);

	const confirmRemove = (member: OrganizationMember) => {
		if (remove.loading) return;
		memberPendingRemoval = member;
		keepCollaborations = false;
		removeConfirmOpen = true;
	};

	const removeSelected = async () => {
		const pending = memberPendingRemoval;
		if (!pending) return;
		await remove.run(pending, !keepCollaborations);
		if (!remove.error) removeConfirmOpen = false;
	};
</script>

<SettingsHeader title="Members" description="People who can act on behalf of this organization." />

{#snippet panel()}
	<SettingsToolbar>
		{#snippet start()}
			<DocsButton href="https://docs.tangled.org/guides/organizations" />
		{/snippet}
		{#snippet end()}
			{#if viewerIsOwner}
				<Button href={addHref} icon={Plus}>Add member</Button>
			{/if}
		{/snippet}
	</SettingsToolbar>

	<ErrorAlert label={members.error} />
	<ErrorAlert label={remove.data ?? undefined} />
	<ErrorAlert label={visibility.error} />
	<ErrorAlert label={leave.error} />

	{#if members.loading}
		<Bones capture={settingsSettingspanelContentSkeletonFixture} />
	{:else if members.data?.members.length === 0}
		<SettingsEmpty message="No members yet" />
	{:else}
		<SettingsList>
			{#each members.data?.members ?? [] as member (member.did)}
				<SettingsRow>
					{#snippet label()}
						<span class="flex min-w-0 flex-col gap-2xs">
							<User handle={nameOf(member)} did={member.did} size="regular" link />
							<span class="typography-paragraph-regular text-foreground-muted">
								{MEMBERSHIP_ROLE_LABELS[member.role]}
							</span>
						</span>
					{/snippet}
					{#if member.did === auth.currentDid}
						{#if member.role === "member"}
							<Button
								variant="ghost"
								class="text-foreground-danger"
								icon={LogOut}
								onclick={() => (leaveConfirmOpen = true)}
							>
								Leave
							</Button>
						{/if}
					{:else if viewerIsOwner}
						<MoreMenu label={`More actions for ${nameOf(member)}`}>
							<DropdownItem danger icon={Trash} onclick={() => confirmRemove(member)}>
								Remove
							</DropdownItem>
						</MoreMenu>
					{/if}
				</SettingsRow>
			{/each}
		</SettingsList>
	{/if}

	{#if members.data && viewerIsOwner}
		{#if !publishedKnown}
			<ErrorAlert
				label="Couldn't read this organization's member records. Please reload the page to retry."
			/>
		{/if}
		<SettingsRow title="Public members" description={publicMembersDescription} stack>
			<Toggle
				bind:checked={pendingPublished}
				aria-label="Public members"
				disabled={visibility.loading || !publishedKnown}
			/>
		</SettingsRow>
		<div class="flex w-full flex-wrap justify-end gap-md">
			<SettingsSaveBar
				{dirty}
				saving={visibility.loading}
				onreset={() => (pendingPublished = published)}
				onsave={saveVisibility}
			/>
		</div>
	{/if}
{/snippet}

<div class="flex w-full flex-col gap-md">
	{#if delegating.loading}
		<Bones capture={settingsSettingspanelContentSkeletonFixture} />
	{:else if delegating.data === false}
		<SettingsEmpty
			message="This organization isn't hosted on a Tranquil PDS, so Tangled can't invite or remove its members."
		/>
	{:else}
		{@render panel()}
	{/if}
</div>

<Modal bind:open={removeConfirmOpen} title="Remove member?" description={removalDescription}>
	<ErrorAlert label={remove.error} />
	<Checkbox bind:checked={keepCollaborations} disabled={remove.loading}>
		Retain collaborator access on the org's repositories
	</Checkbox>
	{#snippet footer()}
		<Button
			class="flex-1"
			disabled={remove.loading}
			onclick={() => (removeConfirmOpen = false)}
		>
			Cancel
		</Button>
		<Button
			variant="destructive"
			class="flex-1"
			loading={remove.loading}
			disabled={remove.loading}
			onclick={() => void removeSelected()}
		>
			Remove member
		</Button>
	{/snippet}
</Modal>

<ConfirmModal
	bind:open={leaveConfirmOpen}
	title="Leave organization?"
	description={`You'll lose access to ${handle}'s repositories and members.`}
	confirmLabel="Leave"
	loading={leave.loading}
	onconfirm={leave.run}
/>

<ConfirmModal
	bind:open={publishConfirmOpen}
	title="Make the member list public?"
	description="The list of members will become public. If you turn it on by accident then turn it back off, copies of the members will remain on the wider internet. Regardless of this, the current members will retain their (currently private) access either way. Are you sure?"
	confirmLabel="Publish"
	variant="primary"
	loading={visibility.loading}
	onconfirm={publishSelected}
/>
