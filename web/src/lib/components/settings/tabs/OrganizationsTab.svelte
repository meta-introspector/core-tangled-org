<script lang="ts">
	import { profileIdentifier } from "#lib/api/identity.ts";
	import { resolve } from "$app/paths";
	import { isHandle, type Did } from "@atcute/lexicons/syntax";
	import Building from "$icon/building-2";
	import LogOut from "$icon/log-out";
	import Plus from "$icon/plus";
	import Search from "$icon/search";
	import SettingsIcon from "$icon/settings";
	import { createAction, createLoad } from "#lib/action.svelte.ts";
	import { createBobbinClient } from "#lib/api/client.ts";
	import { hideMembership, isMembershipShown, showMembership } from "#lib/api/membership.ts";
	import {
		leaveOrganization,
		listUserOrganizations,
		type UserOrganization
	} from "#lib/api/organizations.ts";
	import { getAuth } from "#lib/auth.svelte.ts";
	import settingsSettingspanelContentSkeletonFixture from "#lib/bones/settings-settingspanel--content-skeleton-fixture.bones.json";
	import SettingsEmpty from "#lib/components/settings/SettingsEmpty.svelte";
	import SettingsHeader from "#lib/components/settings/SettingsHeader.svelte";
	import SettingsList from "#lib/components/settings/SettingsList.svelte";
	import SettingsRow from "#lib/components/settings/SettingsRow.svelte";
	import SettingsToolbar from "#lib/components/settings/SettingsToolbar.svelte";
	import Bones from "#lib/components/ui/Bones.svelte";
	import Button from "#lib/components/ui/Button.svelte";
	import ConfirmModal from "#lib/components/ui/ConfirmModal.svelte";
	import ErrorAlert from "#lib/components/ui/Error.svelte";
	import Input from "#lib/components/ui/Input.svelte";
	import Toggle from "#lib/components/ui/Toggle.svelte";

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

	const shown = createLoad(async (): Promise<string[]> => {
		const agent = auth.agent;
		const organizations = loaded.data;
		if (!agent || !organizations) return [];
		const flags = await Promise.all(
			organizations.map((organization) => isMembershipShown(agent, organization.did as Did))
		);
		return organizations.filter((_, index) => flags[index]).map(({ did }) => did);
	});

	const setShown = createAction(async (organization: UserOrganization, visible: boolean) => {
		const agent = auth.agent;
		if (!agent) return;
		const did = organization.did as Did;
		await (visible ? showMembership(agent, did) : hideMembership(agent, did));
		shown.update((dids) =>
			visible
				? [...dids.filter((shownDid) => shownDid !== did), did]
				: dids.filter((shownDid) => shownDid !== did)
		);
	});

	const leave = createAction(async (organization: UserOrganization) => {
		const agent = auth.agent;
		if (!agent) return;
		await leaveOrganization(agent, organization.did as Did, delegationDid);
		loaded.update((organizations) =>
			organizations.filter((candidate) => candidate.did !== organization.did)
		);
	});

	let leaveConfirmOpen = $state(false);
	let organizationPendingLeave = $state<UserOrganization | null>(null);

	const confirmLeave = (organization: UserOrganization) => {
		if (leave.loading) return;
		organizationPendingLeave = organization;
		leaveConfirmOpen = true;
	};

	const leaveSelected = async () => {
		const pending = organizationPendingLeave;
		if (!pending) return;
		await leave.run(pending);
		if (!leave.error) leaveConfirmOpen = false;
	};

	let query = $state("");

	const filtered = $derived.by(() => {
		const organizations = loaded.data ?? [];
		const needle = query.trim().toLowerCase();
		if (!needle) return organizations;
		return organizations.filter((organization) =>
			organization.handle.toLowerCase().includes(needle)
		);
	});
</script>

<SettingsHeader
	title="Organizations"
	description="Organizations gather repositories and people under a shared handle. You can belong to as many as you like."
/>

<div class="flex w-full flex-col gap-md">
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
	<ErrorAlert label={shown.error} />
	<ErrorAlert label={setShown.error} />

	{#if loaded.loading}
		<Bones capture={settingsSettingspanelContentSkeletonFixture} />
	{:else if loaded.data?.length === 0}
		<SettingsEmpty message="You are not part of any organization yet" />
	{:else if filtered.length === 0}
		<SettingsEmpty message="No organization matches your search" />
	{:else}
		<SettingsList>
			{#each filtered as organization (organization.did)}
				{@const actor = profileIdentifier(
					isHandle(organization.handle) ? organization.handle : undefined,
					organization.did
				)}
				<SettingsRow
					stack
					icon={Building}
					title={organization.handle}
					href={`/${actor}`}
					description={organization.role === "owner" ? "Owner" : "Member"}
				>
					<Toggle
						size="small"
						checked={shown.data?.includes(organization.did) ?? false}
						disabled={shown.loading || setShown.loading}
						onchange={(event) =>
							setShown.run(organization, event.currentTarget.checked)}
					>
						Public
					</Toggle>
					{#if organization.role === "member"}
						<Button
							variant="ghost"
							class="text-foreground-danger"
							icon={LogOut}
							onclick={() => confirmLeave(organization)}
						>
							Leave
						</Button>
					{/if}
					<Button
						variant="ghost"
						href={resolve(`/${actor}?tab=settings` as "/")}
						icon={SettingsIcon}
					>
						Settings
					</Button>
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
