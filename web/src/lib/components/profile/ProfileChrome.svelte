<script lang="ts">
	import type { Snippet } from "svelte";
	import { setContext } from "svelte";
	import { createBobbinClient } from "$lib/api/client";
	import { IdentityCache } from "$lib/api/identity";
	import { getAuth } from "$lib/auth.svelte";
	import type { ProfileRecord } from "$lib/api/records";
	import EmptyState from "$lib/components/ui/EmptyState.svelte";
	import TabPanel from "$lib/components/ui/TabPanel.svelte";
	import { createProfileCounts, PROFILE_COUNTS_KEY } from "$lib/components/profile/counts.svelte";
	import { fetchVouchesPage } from "$lib/components/profile/pages";
	import ProfileCard from "$lib/components/profile/ProfileCard.svelte";
	import ProfileTabs from "$lib/components/profile/ProfileTabs.svelte";
	import OrganizationChrome from "$lib/components/profile/organization/OrganizationChrome.svelte";
	import type { DirectVouch, NetworkVouch, ProfileCounts } from "$lib/components/profile/types";

	interface Props {
		identity: { did: string; handle: string };
		profile: ProfileRecord | null;
		loadedCounts: ProfileCounts;
		viewerFollowRkey?: string | null;
		viewerVouch: DirectVouch | null;
		notJoined: boolean;
		bobbinUrl: string;
		activeTab: string;
		content: Snippet;
	}

	let {
		identity,
		profile,
		loadedCounts,
		viewerFollowRkey,
		viewerVouch,
		notJoined,
		bobbinUrl,
		activeTab,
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

	$effect(() => {
		if (profile?.isOrganization) return;
		const agent = auth.agent;
		const did = identity.did;
		const viewerDid = auth.currentDid;
		networkVouches = [];
		if (!agent) return;

		let cancelled = false;
		const ctx = createBobbinClient({ serviceUrl: bobbinUrl, agent });
		const cache = new IdentityCache(createBobbinClient({ serviceUrl: bobbinUrl }));
		fetchVouchesPage(ctx, { did, cache })
			.then((page) => {
				if (cancelled) return;
				networkVouches = page.items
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
	<EmptyState message={`${identity.handle} hasn't joined Tangled yet.`} />
{:else}
	{#if profile?.isOrganization}
		<OrganizationChrome
			{identity}
			{profile}
			{counts}
			{viewerFollowRkey}
			{activeTab}
			{content}
		/>
	{:else}
		<ProfileTabs handle={identity.handle} active={activeTab} {counts} />
		<TabPanel as="div" padded={false} class="grid md:grid-cols-11 md:gap-4 md:p-6">
			<aside
				class="p-6 md:col-span-3 md:p-0 {activeTab !== 'overview' ? 'hidden md:block' : ''}"
			>
				<ProfileCard
					{identity}
					{profile}
					followers={counts.followers}
					following={counts.following}
					{viewerFollowRkey}
					{viewerVouch}
					{networkVouches}
				/>
			</aside>
			<div
				class="min-w-0 border-t border-border-default p-6 md:col-span-8 md:border-t-0 md:p-0"
			>
				{@render content()}
			</div>
		</TabPanel>
	{/if}
{/if}
