<script lang="ts">
	import Skeleton from "#lib/components/ui/Skeleton.svelte";
	import { sampleMembers } from "#routes/[handle]/settings/members/MembersTab.samples.ts";
	import { profileIdentifier } from "#lib/api/identity.ts";
	import type { Did, Handle } from "@atcute/lexicons/syntax";
	import { goto, replaceState } from "$app/navigation";
	import { resolve } from "$app/paths";
	import { page } from "$app/state";
	import { createAction, createLoad } from "#lib/action.svelte.ts";
	import { createBobbinClient } from "#lib/api/client.ts";
	import { leaveOrganization } from "#lib/api/organizations.ts";
	import {
		listMemberCollaborations,
		listOrganizationMembers,
		removeOrganizationMember,
		type MemberCollaboration,
		type OrganizationMember
	} from "#lib/api/orgMembers.ts";
	import { getAuth } from "#lib/auth.svelte.ts";
	import { pluralize } from "#lib/format.ts";
	import Button from "#lib/components/ui/Button.svelte";
	import ConfirmModal from "#lib/components/ui/ConfirmModal.svelte";
	import DropdownItem from "#lib/components/ui/DropdownItem.svelte";
	import ErrorAlert from "#lib/components/ui/Error.svelte";
	import Input from "#lib/components/ui/Input.svelte";
	import Modal from "#lib/components/ui/Modal.svelte";
	import MoreMenu from "#lib/components/ui/MoreMenu.svelte";
	import Spinner from "#lib/components/ui/Spinner.svelte";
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
		handle: Handle;
		did: Did;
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

	const collaborations = createAction((member: OrganizationMember) =>
		listMemberCollaborations(
			createBobbinClient({ serviceUrl: auth.bobbinUrl }),
			did as Did,
			member.did
		)
	);

	const remove = createAction(
		async (
			member: OrganizationMember,
			repos: readonly MemberCollaboration[]
		): Promise<string | null> => {
			const agent = auth.agent;
			if (!agent) return null;
			const failed = await removeOrganizationMember(agent, did as Did, member.did, repos);
			members.update((list) => list.filter((candidate) => candidate.did !== member.did));
			if (failed.length === 0) return null;
			return `${nameOf(member)} is still a collaborator on ${failed.map((repo) => repo.name).join(", ")}. Remove them in the access settings of each repository.`;
		}
	);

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

	// the filter lives in ?q= so Back restores it
	let query = $state(page.url.searchParams.get("q") ?? "");
	const keepQuery = () => {
		const params = [...new URLSearchParams(location.search)].filter(([key]) => key !== "q");
		if (query) params.push(["q", query]);
		const search = params.length > 0 ? `?${new URLSearchParams(params)}` : "";
		replaceState(resolve(`${page.url.pathname}${search}` as "/"), page.state);
	};
	const nameOf = (member: OrganizationMember) => member.handle ?? member.did;
	const matching = (list: OrganizationMember[]) =>
		list.filter((member) => nameOf(member).toLowerCase().includes(query.trim().toLowerCase()));

	let removeConfirmOpen = $state(false);
	let memberPendingRemoval = $state<OrganizationMember | null>(null);

	const pendingCollaborations = $derived(collaborations.data ?? []);
	const removingMemberOnly = $derived(
		pendingCollaborations.length > 0 && remove.args?.[1].length === 0
	);

	const confirmRemove = (member: OrganizationMember) => {
		if (remove.loading) return;
		memberPendingRemoval = member;
		removeConfirmOpen = true;
		void collaborations.run(member);
	};

	const removeSelected = async (repos: readonly MemberCollaboration[]) => {
		const pending = memberPendingRemoval;
		if (!pending) return;
		await remove.run(pending, repos);
		if (!remove.error) removeConfirmOpen = false;
	};
</script>

<SettingsHeader title="Members" description="People who can act on behalf of this organization." />

<div class="flex w-full flex-col gap-md">
	<SettingsToolbar>
		{#snippet start()}
			<Input
				bind:value={query}
				oninput={keepQuery}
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
	<ErrorAlert label={remove.data ?? undefined} />
	<ErrorAlert label={leave.error} />

	<Skeleton
		id={`settings-members:${did}`}
		data={members.data}
		error={members.error}
		empty={members.data?.length === 0}
		sample={sampleMembers}
	>
		{#snippet children(list: OrganizationMember[])}
			{@const filtered = matching(list)}
			{#if filtered.length === 0}
				<SettingsEmpty message="No member matches your search" />
			{:else}
				<SettingsList>
					{#each filtered as member (member.did)}
						<SettingsRow>
							{#snippet label()}
								<span class="flex min-w-0 flex-col gap-2xs">
									<User handle={nameOf(member)} did={member.did} size="regular" />
									<span
										class="typography-paragraph-regular text-foreground-muted"
									>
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
									<DropdownItem
										danger
										icon={Trash}
										onclick={() => confirmRemove(member)}
									>
										Remove
									</DropdownItem>
								</MoreMenu>
							{/if}
						</SettingsRow>
					{/each}
				</SettingsList>
			{/if}
		{/snippet}
		{#snippet emptyMessage()}
			<SettingsEmpty message="No members yet" />
		{/snippet}
	</Skeleton>
</div>

<Modal
	bind:open={removeConfirmOpen}
	size={pendingCollaborations.length > 0 ? "wide" : "regular"}
	title="Remove member?"
	description={memberPendingRemoval
		? `${nameOf(memberPendingRemoval)} will no longer be able to act on behalf of this organization. An owner has to invite them back.`
		: undefined}
>
	{#if collaborations.loading}
		<p class="flex items-center gap-xs typography-paragraph-small text-foreground-muted">
			<Spinner class="size-4" />
			Checking the repositories of this organization…
		</p>
	{:else if pendingCollaborations.length > 0 && memberPendingRemoval}
		<div class="flex flex-col gap-xs">
			<p class="text-foreground-muted">
				{nameOf(memberPendingRemoval)} is also a collaborator on {pluralize(
					pendingCollaborations.length,
					"repository",
					"repositories"
				)} of this organization:
			</p>
			<ul class="flex max-h-40 flex-col gap-2xs overflow-y-auto">
				{#each pendingCollaborations as repo (repo.repoDid)}
					<li class="truncate font-medium">{repo.name}</li>
				{/each}
			</ul>
		</div>
	{/if}
	<ErrorAlert label={collaborations.error} />
	<ErrorAlert label={remove.error} />
	{#snippet footer()}
		{#if pendingCollaborations.length > 0}
			<Button
				class="flex-1"
				loading={removingMemberOnly}
				disabled={remove.loading}
				onclick={() => removeSelected([])}
			>
				Continue without removal
			</Button>
		{:else}
			<Button
				class="flex-1"
				disabled={remove.loading}
				onclick={() => (removeConfirmOpen = false)}
			>
				Cancel
			</Button>
		{/if}
		<Button
			variant="destructive"
			class="flex-1"
			loading={remove.loading && !removingMemberOnly}
			disabled={collaborations.loading || remove.loading}
			onclick={() => removeSelected(pendingCollaborations)}
		>
			{pendingCollaborations.length > 0
				? `Remove collaborator from ${pluralize(pendingCollaborations.length, "repo", "repos")}`
				: "Remove"}
		</Button>
	{/snippet}
</Modal>

<ConfirmModal
	bind:open={leaveConfirmOpen}
	title="Leave organization?"
	description={`You will lose access to the repositories and members of ${handle}. An owner has to invite you back.`}
	confirmLabel="Leave"
	loading={leave.loading}
	onconfirm={leave.run}
/>
