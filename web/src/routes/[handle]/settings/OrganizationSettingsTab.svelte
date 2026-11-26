<script lang="ts">
	import type { Did, Handle } from "@atcute/lexicons/syntax";
	import { profileIdentifier } from "#lib/api/identity.ts";
	import { page } from "$app/state";
	import { getOrCreateDelegatedSession } from "#lib/api/actAs.ts";
	import { createLoad } from "#lib/action.svelte.ts";
	import {
		listPublicMembers,
		viewerControlsOrganization,
		viewerOwnsOrganization
	} from "#lib/api/organizations.ts";
	import { orgPdsSupportsDelegation } from "#lib/api/orgPds.ts";
	import { hasMemberRecord, listMembershipAcceptances } from "#lib/api/membership.ts";
	import { createBobbinClient } from "#lib/api/client.ts";
	import { didOf } from "#lib/api/syntax.ts";
	import EmptyState from "#lib/components/ui/EmptyState.svelte";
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
	}

	let { identity, profile }: Props = $props();

	const auth = getAuth();
	const orgDid = $derived(didOf(identity.did));
	const isSelf = $derived(auth.currentDid === identity.did);
	const controls = createLoad(async () => {
		const agent = auth.agent;
		if (!agent || isSelf) return false;
		return viewerControlsOrganization(agent, orgDid);
	});
	const owns = createLoad(async () => {
		const agent = auth.agent;
		if (!agent) return false;
		if (isSelf) return true;
		if (!controls.data) return false;
		return viewerOwnsOrganization(agent, orgDid);
	});
	const listed = createLoad(async () => {
		const agent = auth.agent;
		if (!agent || controls.data !== false || !profile?.isOrganization) return false;
		const ctx = createBobbinClient({ serviceUrl: auth.bobbinUrl });
		const members = await listPublicMembers(ctx, orgDid);
		return members.some((item) => item.subject === agent.sub);
	});
	const delegating = createLoad(async () => {
		if (!profile?.isOrganization) return true;
		return orgPdsSupportsDelegation(orgDid);
	});

	// Remember that we're only getting implied that from a public PDS record, there *may* be a Tranquil PDS private delegation involved. But the ref PDS ones won't have that. Hope for the best, plan for the worst. For public orgs and their public PDS records we shouldn't show settings for example until the member in question has made an acceptance record.
	const invited = createLoad(async () => {
		const agent = auth.agent;
		if (!agent || isSelf || controls.data !== true || !profile?.isOrganization) return false;
		const orgAgent = await getOrCreateDelegatedSession(agent, orgDid).catch(() => null);
		if (!orgAgent) return false;
		const accepted = await listMembershipAcceptances(agent)
			.then((rows) => rows.some((row) => row.did === orgDid))
			.catch(() => false);
		return !accepted && hasMemberRecord(orgAgent, didOf(agent.sub));
	});

	const blocked = $derived(
		invited.data
			? `You've been invited to ${identity.handle}. In order to appear on the public member list, please accept the invitation from your organizations page or the notification.`
			: listed.data && delegating.data === false
				? "You're on this organization's public member list. It isn't hosted on a Tranquil PDS, so it can't delegate control to you. Only someone who can sign in as the organization can change its members & perform other actions."
				: "This organization isn't connected to your account yet. You're on its public member list, but it isn't delegated to you. Sign in as the organization account directly, or ask an owner to invite you from the members page."
	);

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

{#if controls.loading || (invited.loading && controls.data)}
	<Bones capture={settingsSettingspanelContentSkeletonFixture} />
{:else if controls.error}
	<div class={profile?.isOrganization ? "p-xl" : ""}>
		<Error size="large" label={controls.error} />
	</div>
{:else if (controls.data || isSelf) && !invited.data}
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
			<MembersTab handle={identity.handle} did={identity.did} />
		{:else if section === "invite"}
			{#if delegating.data === false}
				<div class={profile?.isOrganization ? "p-xl" : ""}>
					<EmptyState
						message="This organization isn't hosted on a Tranquil PDS, so Tangled can't invite or remove its members."
					/>
				</div>
			{:else}
				<InviteMembers handle={identity.handle} did={identity.did} />
			{/if}
		{:else}
			<OrganizationProfileTab {identity} {profile} owner={owns.data} />
		{/if}
	</SettingsPanel>
{:else if invited.data || (listed.data && !delegating.loading)}
	<SettingsPanel {items} {active} label="Organization" framed={false}>
		<div class={profile?.isOrganization ? "p-xl" : ""}>
			<EmptyState message={blocked} />
		</div>
	</SettingsPanel>
{:else if listed.loading}
	<Bones capture={settingsSettingspanelContentSkeletonFixture} />
{:else}
	<div class={profile?.isOrganization ? "p-xl" : ""}>
		<Error size="large" label="You don't have the permissions to view this page" />
	</div>
{/if}
