<script lang="ts">
	import Skeleton from "#lib/components/ui/Skeleton.svelte";
	import { sampleOrganizations } from "#lib/components/settings/tabs/OrganizationsTab.samples.ts";
	import { profileIdentifier } from "#lib/api/identity.ts";
	import { replaceState } from "$app/navigation";
	import { resolve } from "$app/paths";
	import { page } from "$app/state";
	import { isHandle, type Did } from "@atcute/lexicons/syntax";
	import Building from "$icon/building-2";
	import LogOut from "$icon/log-out";
	import Plus from "$icon/plus";
	import Search from "$icon/search";
	import SettingsIcon from "$icon/settings";
	import { createAction, createLoad } from "#lib/action.svelte.ts";
	import { createBobbinClient } from "#lib/api/client.ts";
	import {
		leaveOrganization,
		listUserOrganizations,
		type UserOrganization
	} from "#lib/api/organizations.ts";
	import { getAuth } from "#lib/auth.svelte.ts";
	import SettingsEmpty from "#lib/components/settings/SettingsEmpty.svelte";
	import SettingsHeader from "#lib/components/settings/SettingsHeader.svelte";
	import SettingsList from "#lib/components/settings/SettingsList.svelte";
	import SettingsRow from "#lib/components/settings/SettingsRow.svelte";
	import SettingsToolbar from "#lib/components/settings/SettingsToolbar.svelte";
	import Button from "#lib/components/ui/Button.svelte";
	import ConfirmModal from "#lib/components/ui/ConfirmModal.svelte";
	import ErrorAlert from "#lib/components/ui/Error.svelte";
	import Input from "#lib/components/ui/Input.svelte";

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

	// the filter lives in ?q= so Back restores it
	let query = $state(page.url.searchParams.get("q") ?? "");
	const keepQuery = () => {
		const params = [...new URLSearchParams(location.search)].filter(([key]) => key !== "q");
		if (query) params.push(["q", query]);
		const search = params.length > 0 ? `?${new URLSearchParams(params)}` : "";
		replaceState(resolve(`${page.url.pathname}${search}` as "/"), page.state);
	};

	const matching = (organizations: UserOrganization[]) => {
		const needle = query.trim().toLowerCase();
		if (!needle) return organizations;
		return organizations.filter((organization) =>
			organization.handle.toLowerCase().includes(needle)
		);
	};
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
				oninput={keepQuery}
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

	<Skeleton
		id={auth.currentUser ? `settings-organizations:${auth.currentUser.did}` : undefined}
		data={loaded.data}
		error={loaded.error}
		empty={loaded.data?.length === 0}
		sample={sampleOrganizations}
	>
		{#snippet children(organizations: UserOrganization[])}
			{@const filtered = matching(organizations)}
			{#if filtered.length === 0}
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
		{/snippet}
		{#snippet emptyMessage()}
			<SettingsEmpty message="You are not part of any organization yet" />
		{/snippet}
	</Skeleton>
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
