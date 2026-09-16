<script lang="ts">
	import { resolve } from "$app/paths";
	import Building from "$icon/building-2";
	import LogOut from "$icon/log-out";
	import Plus from "$icon/plus";
	import Search from "$icon/search";
	import SettingsIcon from "$icon/settings";
	import {
		userOrganizations,
		type OrganizationSummary
	} from "$lib/components/profile/organization/mock";
	import SettingsEmpty from "$lib/components/settings/SettingsEmpty.svelte";
	import SettingsHeader from "$lib/components/settings/SettingsHeader.svelte";
	import SettingsList from "$lib/components/settings/SettingsList.svelte";
	import SettingsRow from "$lib/components/settings/SettingsRow.svelte";
	import SettingsToolbar from "$lib/components/settings/SettingsToolbar.svelte";
	import Button from "$lib/components/ui/Button.svelte";
	import Input from "$lib/components/ui/Input.svelte";
	import Tag from "$lib/components/ui/Tag.svelte";

	let organizations = $state<OrganizationSummary[]>([...userOrganizations]);
	let query = $state("");

	const filtered = $derived.by(() => {
		const needle = query.trim().toLowerCase();
		if (!needle) return organizations;
		return organizations.filter(
			(organization) =>
				organization.handle.toLowerCase().includes(needle) ||
				(organization.description?.toLowerCase().includes(needle) ?? false)
		);
	});

	const leave = (did: string) => {
		organizations = organizations.filter((organization) => organization.did !== did);
	};

	const counts = (organization: OrganizationSummary) =>
		`${organization.members} ${organization.members === 1 ? "member" : "members"} · ${organization.repos} ${organization.repos === 1 ? "repository" : "repositories"}`;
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
				class="w-full sm:w-72"
			/>
		{/snippet}
		{#snippet end()}
			<Button href="/settings/organizations/new" icon={Plus}>Create an organization</Button>
		{/snippet}
	</SettingsToolbar>

	{#if organizations.length === 0}
		<SettingsEmpty message="You are not part of any organization yet" />
	{:else if filtered.length === 0}
		<SettingsEmpty message="No organization matches your search" />
	{:else}
		<SettingsList>
			{#each filtered as organization (organization.did)}
				<SettingsRow icon={Building} title={organization.handle} stack>
					{#snippet tags()}
						<Tag color="gray" size="small">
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
							href={resolve(`/${organization.handle}/settings` as "/")}
							icon={SettingsIcon}
						>
							Settings
						</Button>
					{/if}
					<Button icon={LogOut} onclick={() => leave(organization.did)}>Leave</Button>
				</SettingsRow>
			{/each}
		</SettingsList>
	{/if}
</div>
