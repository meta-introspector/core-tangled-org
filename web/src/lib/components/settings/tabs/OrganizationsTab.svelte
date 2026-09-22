<script lang="ts">
	import { resolve } from "$app/paths";
	import type { Did } from "@atcute/lexicons/syntax";
	import Building from "$icon/building-2";
	import LogOut from "$icon/log-out";
	import Plus from "$icon/plus";
	import Search from "$icon/search";
	import SettingsIcon from "$icon/settings";
	import Cog from "$icon/cog";
	import UserRound from "$icon/user-round";
	import { createAction, createLoad } from "$lib/action.svelte";
	import { createBobbinClient } from "$lib/api/client";
	import {
		leaveOrganization,
		listUserOrganizations,
		type UserOrganization
	} from "$lib/api/organizations";
	import { getAuth } from "$lib/auth.svelte";
	import settingsSettingspanelContentSkeletonFixture from "$lib/bones/settings-settingspanel--content-skeleton-fixture.bones.json";
	import SettingsEmpty from "$lib/components/settings/SettingsEmpty.svelte";
	import SettingsHeader from "$lib/components/settings/SettingsHeader.svelte";
	import SettingsList from "$lib/components/settings/SettingsList.svelte";
	import SettingsRow from "$lib/components/settings/SettingsRow.svelte";
	import SettingsToolbar from "$lib/components/settings/SettingsToolbar.svelte";
	import Bones from "$lib/components/ui/Bones.svelte";
	import Button from "$lib/components/ui/Button.svelte";
	import ConfirmModal from "$lib/components/ui/ConfirmModal.svelte";
	import DropdownItem from "$lib/components/ui/DropdownItem.svelte";
	import ErrorAlert from "$lib/components/ui/Error.svelte";
	import Input from "$lib/components/ui/Input.svelte";
	import MoreMenu from "$lib/components/ui/MoreMenu.svelte";
	import Tag from "$lib/components/ui/Tag.svelte";

	interface Props {
		delegationDid?: string;
	}

	let { delegationDid = "" }: Props = $props();

	const auth = getAuth();

	const loaded = createLoad(async (): Promise<UserOrganization[]> => {
		const agent = auth.agent;
		if (!agent) return [];
		const ctx = createBobbinClient({ serviceUrl: auth.bobbinUrl });
		return listUserOrganizations(agent, ctx, delegationDid);
	});

	const leave = createAction(async (organization: UserOrganization) => {
		const agent = auth.agent;
		if (!agent) return;
		await leaveOrganization(agent, organization.did as Did, delegationDid);
		loaded.update((organizations) =>
			organizations.filter((candidate) => candidate.did !== organization.did)
		);
	});

	let query = $state("");

	const filtered = $derived.by(() => {
		const organizations = loaded.data ?? [];
		const needle = query.trim().toLowerCase();
		if (!needle) return organizations;
		return organizations.filter(
			(organization) =>
				organization.handle.toLowerCase().includes(needle) ||
				(organization.description?.toLowerCase().includes(needle) ?? false)
		);
	});

	let leaveConfirmOpen = $state(false);
	let organizationPendingLeave = $state<UserOrganization | null>(null);

	const confirmLeave = (organization: UserOrganization) => {
		if (!auth.agent || leave.loading) return;
		organizationPendingLeave = organization;
		leaveConfirmOpen = true;
	};

	const leaveSelected = async () => {
		const pending = organizationPendingLeave;
		if (!pending) return;
		await leave.run(pending);
		if (!leave.error) leaveConfirmOpen = false;
	};

	const counts = (organization: UserOrganization) =>
		`${organization.repos} ${organization.repos === 1 ? "repository" : "repositories"}`;
</script>

<SettingsHeader
	title="Organizations"
	description="Organizations gather repositories and people under a shared handle. You can belong to as many as you like."
/>

<div class="flex w-full flex-col gap-4">
	<SettingsToolbar>
		{#snippet start()}
			<Input
				bind:value={query}
				type="search"
				placeholder="Search organizations"
				aria-label="Search organizations"
				iconLeft={Search}
				class="min-w-0 flex-1"
			/>
		{/snippet}
		{#snippet end()}
			<Button href="/settings/organizations/new" icon={Plus}>Create an organization</Button>
		{/snippet}
	</SettingsToolbar>

	<ErrorAlert label={loaded.error} />
	<ErrorAlert label={leave.error} />

	{#if loaded.loading}
		<Bones capture={settingsSettingspanelContentSkeletonFixture} />
	{:else if loaded.data?.length === 0}
		<SettingsEmpty message="You are not part of any organization yet" />
	{:else if filtered.length === 0}
		<SettingsEmpty message="No organization matches your search" />
	{:else}
		<SettingsList>
			{#each filtered as organization (organization.did)}
				<SettingsRow
					icon={Building}
					title={organization.handle}
					href={`/${organization.handle}`}
					stack
				>
					{#snippet tags()}
						<Tag
							color="gray"
							size="small"
							class="py-0.5"
							icon={organization.role === "owner" ? Cog : UserRound}
						>
							{organization.role === "owner" ? "Owner" : "Member"}
						</Tag>
					{/snippet}
					{#snippet meta()}
						<span class="typography-paragraph-regular text-foreground-muted">
							{organization.description
								? `${organization.description} · ${counts(organization)}`
								: counts(organization)}
						</span>
					{/snippet}
					{#if organization.role === "owner"}
						<Button
							variant="ghost"
							href={resolve(`/${organization.handle}/settings` as "/")}
							icon={SettingsIcon}
						>
							Settings
						</Button>
					{/if}
					<MoreMenu label={`More actions for ${organization.handle}`}>
						<DropdownItem
							danger
							icon={LogOut}
							onclick={() => confirmLeave(organization)}
						>
							Leave
						</DropdownItem>
					</MoreMenu>
				</SettingsRow>
			{/each}
		</SettingsList>
	{/if}
</div>

<ConfirmModal
	bind:open={leaveConfirmOpen}
	title="Leave organization?"
	description={organizationPendingLeave
		? `You will lose access to the repositories and members of ${organizationPendingLeave.handle}. An owner has to invite you back.`
		: undefined}
	confirmLabel="Leave"
	loading={leave.loading}
	onconfirm={leaveSelected}
/>
