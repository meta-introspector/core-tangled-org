<script lang="ts">
	import type { Did, Handle } from "@atcute/lexicons/syntax";
	import { profileIdentifier } from "#lib/api/identity.ts";
	import { page } from "$app/state";
	import { createLoad } from "#lib/action.svelte.ts";
	import { viewerControlsOrganization, viewerOwnsOrganization } from "#lib/api/organizations.ts";
	import type { ProfileRecord } from "#lib/api/records.ts";
	import { getAuth } from "#lib/auth.svelte.ts";
	import settingsSettingspanelContentSkeletonFixture from "#lib/bones/settings-settingspanel--content-skeleton-fixture.bones.json";
	import type { SettingsNavItem } from "#lib/components/settings/SettingsNav.svelte";
	import SettingsPanel from "#lib/components/settings/SettingsPanel.svelte";
	import KnotsTab from "#lib/components/settings/tabs/KnotsTab.svelte";
	import SitesTab from "#lib/components/settings/tabs/SitesTab.svelte";
	import SpindlesTab from "#lib/components/settings/tabs/SpindlesTab.svelte";
	import Bones from "#lib/components/ui/Bones.svelte";
	import Error from "#lib/components/ui/Error.svelte";
	import InviteMembers from "#routes/[handle]/settings/members/InviteMembers.svelte";
	import MembersTab from "#routes/[handle]/settings/members/MembersTab.svelte";
	import OrganizationAvatar from "#routes/[handle]/settings/OrganizationAvatar.svelte";
	import OrganizationHandle from "#routes/[handle]/settings/OrganizationHandle.svelte";
	import OrganizationProfileTab from "#routes/[handle]/settings/OrganizationProfileTab.svelte";
	import User from "$icon/user-round";
	import Volleyball from "$icon/volleyball";
	import Spool from "$icon/spool";
	import Globe from "$icon/globe";
	import Users from "$icon/users";

	interface Props {
		identity: { did: Did; handle: Handle };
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
	const owns = createLoad(async () => {
		const agent = auth.agent;
		if (!agent || !controls.data) return false;
		return viewerOwnsOrganization(agent, delegationDid, identity.did);
	});

	const base = $derived(`/${profileIdentifier(identity.handle, identity.did)}?tab=settings`);
	const items: SettingsNavItem[] = $derived([
		{ id: "profile", label: "Profile", href: base, icon: User },
		{ id: "knots", label: "Knots", href: `${base}&section=knots`, icon: Volleyball },
		{ id: "spindles", label: "Spindles", href: `${base}&section=spindles`, icon: Spool },
		{ id: "sites", label: "Sites", href: `${base}&section=sites`, icon: Globe },
		{ id: "members", label: "Members", href: `${base}&section=members`, icon: Users }
	]);

	const section = $derived(page.url.searchParams.get("section") ?? "profile");
	const active = $derived(
		section === "avatar" || section === "handle"
			? "profile"
			: section === "invite"
				? "members"
				: section
	);
</script>

{#if controls.loading}
	<Bones capture={settingsSettingspanelContentSkeletonFixture} />
{:else if controls.error}
	<div class={profile?.isOrganization ? "p-xl" : ""}>
		<Error size="large" label={controls.error} />
	</div>
{:else if controls.data}
	<SettingsPanel {items} {active} label="Organization" framed={false}>
		{#if section === "avatar"}
			<OrganizationAvatar {identity} {profile} />
		{:else if section === "handle"}
			{#if owns.data !== undefined}
				<OrganizationHandle {identity} owner={owns.data} />
			{/if}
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
			<OrganizationProfileTab {identity} {profile} owner={owns.data} />
		{/if}
	</SettingsPanel>
{:else}
	<div class={profile?.isOrganization ? "p-xl" : ""}>
		<Error size="large" label="You don't have the permissions to view this page" />
	</div>
{/if}
