<script lang="ts">
	import { isSample } from "#lib/components/ui/sample.ts";
	import type { Did, Handle } from "@atcute/lexicons/syntax";
	import type { Snippet } from "svelte";
	import { setContext } from "svelte";
	import { createBobbinClient } from "#lib/api/client.ts";
	import { IdentityCache } from "#lib/api/identity.ts";
	import { getAuth } from "#lib/auth.svelte.ts";
	import type { Moderation } from "#lib/api/moderationLabels.ts";
	import type { ProfileRecord } from "#lib/api/records.ts";
	import {
		createProfileCounts,
		PROFILE_COUNTS_KEY
	} from "#lib/components/profile/counts.svelte.ts";
	import { resolveVouches } from "#lib/components/profile/pages.ts";
	import NotJoinedProfile from "#lib/components/profile/NotJoinedProfile.svelte";
	import { networkVouchesFor } from "#lib/components/profile/vouchBadge.svelte.ts";
	import { directVouch } from "#lib/components/profile/vouchRelationship.ts";
	import OrganizationChrome from "#lib/components/profile/organization/OrganizationChrome.svelte";
	import UserProfileChrome from "#lib/components/profile/UserProfileChrome.svelte";
	import type {
		DirectVouch,
		NetworkVouch,
		ProfileCounts
	} from "#lib/components/profile/types.ts";

	interface Props {
		identity: { did: Did; handle: Handle };
		profile: ProfileRecord | null;
		loadedCounts: ProfileCounts;
		viewerFollowRkey?: string | null;
		notJoined: boolean;
		bobbinUrl: string;
		delegationDid?: string;
		activeTab: string;
		moderation?: Moderation;
		content: Snippet;
	}

	let {
		identity,
		profile,
		loadedCounts,
		viewerFollowRkey,
		notJoined,
		bobbinUrl,
		delegationDid,
		activeTab,
		moderation,
		content
	}: Props = $props();

	// setContext refuses to run after an await, so the shell awaits the props first
	const profileCounts = createProfileCounts(
		() => identity.did,
		() => loadedCounts
	);
	setContext(PROFILE_COUNTS_KEY, profileCounts);
	const counts = $derived(profileCounts.value);

	// network vouches need the viewer's oauth agent, which only lives in the browser
	const auth = getAuth();
	let networkVouches = $state<NetworkVouch[]>([]);
	let viewerVouch = $state<DirectVouch | null>(null);

	const inSample = isSample();

	$effect(() => {
		if (inSample || profile?.isOrganization) return;
		const agent = auth.agent;
		const did = identity.did;
		const viewerDid = auth.currentDid;
		networkVouches = [];
		viewerVouch = null;
		if (!agent || !viewerDid) return;

		let cancelled = false;
		const cache = new IdentityCache(createBobbinClient({ serviceUrl: bobbinUrl }));
		networkVouchesFor(auth, did)
			.then(async (items) => {
				const resolved = await resolveVouches([...items], did, cache);
				if (cancelled) return;
				viewerVouch = directVouch({ viewer: viewerDid, actor: did, vouches: items });
				networkVouches = resolved
					.filter((v) => v.direction === "incoming" && v.did !== viewerDid)
					.map((v) => ({ did: v.did, handle: v.handle, kind: v.kind }));
			})
			.catch(() => {
				if (!cancelled) networkVouches = [];
			});
		return () => {
			cancelled = true;
		};
	});
</script>

{#if notJoined}
	<NotJoinedProfile handle={identity.handle} />
{:else}
	{#if profile?.isOrganization}
		<OrganizationChrome
			{identity}
			{profile}
			{counts}
			{viewerFollowRkey}
			{delegationDid}
			{activeTab}
			{moderation}
			{content}
		/>
	{:else}
		<UserProfileChrome
			{identity}
			{profile}
			{counts}
			{viewerFollowRkey}
			{viewerVouch}
			{networkVouches}
			{activeTab}
			{moderation}
			{content}
		/>
	{/if}
{/if}
