<script lang="ts">
	import { profileIdentifier } from "#lib/api/identity.ts";
	import type { Did } from "@atcute/lexicons/syntax";
	import { goto } from "$app/navigation";
	import { resolve } from "$app/paths";
	import { createAction, createLoad } from "#lib/action.svelte.ts";
	import { leaveOrganization } from "#lib/api/organizations.ts";
	import {
		listOrganizationMembers,
		removeOrganizationMember,
		type OrganizationMember
	} from "#lib/api/orgMembers.ts";
	import { getAuth } from "#lib/auth.svelte.ts";
	import settingsSettingspanelContentSkeletonFixture from "#lib/bones/settings-settingspanel--content-skeleton-fixture.bones.json";
	import Bones from "#lib/components/ui/Bones.svelte";
	import Button from "#lib/components/ui/Button.svelte";
	import ConfirmModal from "#lib/components/ui/ConfirmModal.svelte";
	import DropdownItem from "#lib/components/ui/DropdownItem.svelte";
	import ErrorAlert from "#lib/components/ui/Error.svelte";
	import Input from "#lib/components/ui/Input.svelte";
	import MoreMenu from "#lib/components/ui/MoreMenu.svelte";
	import User from "#lib/components/ui/User.svelte";
	import SettingsEmpty from "#lib/components/settings/SettingsEmpty.svelte";
	import SettingsHeader from "#lib/components/settings/SettingsHeader.svelte";
	import SettingsToolbar from "#lib/components/settings/SettingsToolbar.svelte";
	import SettingsList from "#lib/components/settings/SettingsList.svelte";
	import SettingsRow from "#lib/components/settings/SettingsRow.svelte";
	import LogOut from "$icon/log-out";
	import Plus from "$icon/plus";
	import Search from "$icon/search";
	import Trash from "$icon/trash-2";

	interface Props {
		handle: string;
		did: string;
		delegationDid?: string;
	}

	let { handle, did, delegationDid = "" }: Props = $props();
	const addHref = $derived(
		resolve(`/${profileIdentifier(handle, did)}?tab=settings&section=invite` as "/")
	);

	const auth = getAuth();

	const members = createLoad(async (): Promise<OrganizationMember[]> => {
		const agent = auth.agent;
		if (!agent) return [];
		return listOrganizationMembers(agent, did as Did);
	});

	const remove = createAction(async (member: OrganizationMember) => {
		const agent = auth.agent;
		if (!agent) return;
		await removeOrganizationMember(agent, did as Did, member.did);
		members.update((list) => list.filter((candidate) => candidate.did !== member.did));
	});

	const leave = createAction(async () => {
		const agent = auth.agent;
		if (!agent) return;
		await leaveOrganization(agent, did as Did, delegationDid);
		await goto(resolve("/settings/organizations"));
	});

	let leaveConfirmOpen = $state(false);

	const viewerIsOwner = $derived(
		(members.data ?? []).some(
			(member) => member.did === auth.currentDid && member.role === "owner"
		)
	);

	let query = $state("");
	const nameOf = (member: OrganizationMember) => member.handle ?? member.did;
	const filtered = $derived(
		(members.data ?? []).filter((member) =>
			nameOf(member).toLowerCase().includes(query.trim().toLowerCase())
		)
	);

	let removeConfirmOpen = $state(false);
	let memberPendingRemoval = $state<OrganizationMember | null>(null);

	const confirmRemove = (member: OrganizationMember) => {
		if (remove.loading) return;
		memberPendingRemoval = member;
		removeConfirmOpen = true;
	};

	const removeSelected = async () => {
		const pending = memberPendingRemoval;
		if (!pending) return;
		await remove.run(pending);
		if (!remove.error) removeConfirmOpen = false;
	};
</script>

<SettingsHeader title="Members" description="People who can act on behalf of this organization." />

<div class="flex w-full flex-col gap-md">
	<SettingsToolbar>
		{#snippet start()}
			<Input
				bind:value={query}
				type="search"
				label="Search members"
				placeholder="Search members"
				iconLeft={Search}
				class="min-w-0 flex-1"
			/>
		{/snippet}
		{#snippet end()}
			<Button href={addHref} icon={Plus}>Add member</Button>
		{/snippet}
	</SettingsToolbar>

	<ErrorAlert label={members.error} />
	<ErrorAlert label={remove.error} />
	<ErrorAlert label={leave.error} />

	{#if members.loading}
		<Bones capture={settingsSettingspanelContentSkeletonFixture} />
	{:else if members.data?.length === 0}
		<SettingsEmpty message="No members yet" />
	{:else if filtered.length === 0}
		<SettingsEmpty message="No member matches your search" />
	{:else}
		<SettingsList>
			{#each filtered as member (member.did)}
				<SettingsRow>
					{#snippet label()}
						<span class="flex min-w-0 flex-col gap-2xs">
							<User handle={nameOf(member)} did={member.did} size="regular" link />
							<span class="typography-paragraph-regular text-foreground-muted">
								{member.role === "owner" ? "Owner" : "Member"}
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
</div>

<ConfirmModal
	bind:open={removeConfirmOpen}
	title="Remove member?"
	description={memberPendingRemoval
		? `${nameOf(memberPendingRemoval)} will lose access to the repositories of this organization. An owner has to invite them back.`
		: undefined}
	confirmLabel="Remove"
	loading={remove.loading}
	onconfirm={removeSelected}
/>

<ConfirmModal
	bind:open={leaveConfirmOpen}
	title="Leave organization?"
	description={`You will lose access to the repositories and members of ${handle}. An owner has to invite you back.`}
	confirmLabel="Leave"
	loading={leave.loading}
	onconfirm={leave.run}
/>
