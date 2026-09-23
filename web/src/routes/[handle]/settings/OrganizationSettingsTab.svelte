<script lang="ts">
	import { page } from "$app/state";
	import { createLoad } from "$lib/action.svelte";
	import { viewerControlsOrganization } from "$lib/api/organizations";
	import type { ProfileRecord } from "$lib/api/records";
	import { getAuth } from "$lib/auth.svelte";
	import settingsSettingspanelContentSkeletonFixture from "$lib/bones/settings-settingspanel--content-skeleton-fixture.bones.json";
	import type { SettingsNavItem } from "$lib/components/settings/SettingsNav.svelte";
	import SettingsPanel from "$lib/components/settings/SettingsPanel.svelte";
	import KnotsTab from "$lib/components/settings/tabs/KnotsTab.svelte";
	import SitesTab from "$lib/components/settings/tabs/SitesTab.svelte";
	import SpindlesTab from "$lib/components/settings/tabs/SpindlesTab.svelte";
	import Bones from "$lib/components/ui/Bones.svelte";
	import Error from "$lib/components/ui/Error.svelte";
	import InviteMembers from "$routes/[handle]/settings/members/InviteMembers.svelte";
	import MembersTab from "$routes/[handle]/settings/members/MembersTab.svelte";
	import OrganizationAvatar from "$routes/[handle]/settings/OrganizationAvatar.svelte";
	import OrganizationProfileTab from "$routes/[handle]/settings/OrganizationProfileTab.svelte";
	import User from "$icon/user-round";
	import Volleyball from "$icon/volleyball";
	import Spool from "$icon/spool";
	import Globe from "$icon/globe";
	import Users from "$icon/users";

	interface Props {
		identity: { did: string; handle: string };
		profile: ProfileRecord | null;
		delegationDid?: string;
	}

	let { identity, profile, delegationDid = "" }: Props = $props();

	const auth = getAuth();
	const controls = createLoad(async () => {
		const agent = auth.agent;
		if (!agent || !delegationDid || !profile?.isOrganization) return false;
		return viewerControlsOrganization(agent, delegationDid, identity.did);
	});

	const base = $derived(`/${identity.handle}?tab=settings`);
	const items: SettingsNavItem[] = $derived([
		{ id: "profile", label: "Profile", href: base, icon: User },
		{ id: "knots", label: "Knots", href: `${base}&section=knots`, icon: Volleyball },
		{ id: "spindles", label: "Spindles", href: `${base}&section=spindles`, icon: Spool },
		{ id: "sites", label: "Sites", href: `${base}&section=sites`, icon: Globe },
		{ id: "members", label: "Members", href: `${base}&section=members`, icon: Users }
	]);

	const section = $derived(page.url.searchParams.get("section") ?? "profile");
	const active = $derived(
		section === "avatar" ? "profile" : section === "invite" ? "members" : section
	);
</script>

{#if controls.loading}
	<Bones capture={settingsSettingspanelContentSkeletonFixture} />
{:else if controls.error}
	<div class={profile?.isOrganization ? "p-xl" : ""}>
		<Error size="large" label={controls.error} />
	</div>
{:else if controls.data}
	<SettingsPanel
		{items}
		{active}
		label="Organization"
		class="border-0 md:rounded-none md:border-0"
	>
		{#if section === "avatar"}
			<OrganizationAvatar {identity} {profile} />
		{:else if section === "knots"}
			<KnotsTab />
		{:else if section === "spindles"}
			<SpindlesTab />
		{:else if section === "sites"}
			<SitesTab />
		{:else if section === "members"}
			<MembersTab handle={identity.handle} did={identity.did} {delegationDid} />
		{:else if section === "invite"}
			<InviteMembers handle={identity.handle} did={identity.did} />
		{:else}
			<OrganizationProfileTab {identity} {profile} />
		{/if}
	</SettingsPanel>
{:else}
	<div class={profile?.isOrganization ? "p-xl" : ""}>
		<Error size="large" label="You don't have the permissions to view this page" />
	</div>
{/if}
