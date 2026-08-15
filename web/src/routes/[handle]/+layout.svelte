<script lang="ts">
	import { page } from "$app/state";
	import { setContext } from "svelte";
	import { createProfileCounts, PROFILE_COUNTS_KEY } from "$lib/components/profile/counts.svelte";
	import EmptyState from "$lib/components/ui/EmptyState.svelte";
	import ProfileCard from "$lib/components/profile/ProfileCard.svelte";
	import ProfileTabs from "$lib/components/profile/ProfileTabs.svelte";
	import TabPanel from "$lib/components/ui/TabPanel.svelte";
	import { getAuth } from "$lib/auth.svelte";
	import { createBobbinClient } from "$lib/api/client";
	import { IdentityCache } from "$lib/api/identity";
	import { fetchVouchesPage } from "$lib/components/profile/pages";
	import type { NetworkVouch } from "$lib/components/profile/types";

	let { children, data } = $props();

	const profileCounts = createProfileCounts(
		() => data.identity.did,
		() => data.counts
	);
	setContext(PROFILE_COUNTS_KEY, profileCounts);
	const counts = $derived(profileCounts.value);

	// network vouches are viewer-specific: bobbin derives the trust network from
	// the authenticated viewer, so this is a service-auth'd call that can only run
	// client-side (the oauth agent lives in the browser). anonymous viewers have no
	// network and see nothing. identity resolution stays on an unauthed client since
	// it's public and would otherwise need its own rpc scope.
	const auth = getAuth();
	let networkVouches = $state<NetworkVouch[]>([]);

	$effect(() => {
		const agent = auth.agent;
		const did = data.identity.did;
		const viewerDid = auth.currentDid;
		networkVouches = [];
		if (!agent) return;

		let cancelled = false;
		const bobbinUrl = data.publicConfig.bobbinUrl;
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
	const tabParam = $derived(page.url.searchParams.get("tab") ?? "overview");
	const activeTab = $derived(
		["repos", "starred", "strings", "vouches"].includes(tabParam) ? tabParam : "overview"
	);
</script>

<svelte:head>
	<title>{data.identity.handle} &middot; Tangled</title>
</svelte:head>

<section class="mx-auto w-full max-w-screen-lg py-6">
	{#if data.notJoined}
		<EmptyState message={`${data.identity.handle} hasn't joined Tangled yet.`} />
	{:else}
		<ProfileTabs handle={data.identity.handle} active={activeTab} {counts} />
		<TabPanel as="div" padded={false} class="grid md:grid-cols-11 md:gap-4 md:p-6">
			<aside class="p-6 md:col-span-3 md:p-0">
				<ProfileCard
					identity={data.identity}
					profile={data.profile}
					followers={counts.followers}
					following={counts.following}
					viewerFollowRkey={data.viewerFollowRkey}
					viewerVouch={data.viewerVouch}
					{networkVouches}
				/>
			</aside>
			<div
				class="min-w-0 border-t border-border-default p-6 md:col-span-8 md:border-t-0 md:p-0"
			>
				{@render children()}
			</div>
		</TabPanel>
	{/if}
</section>
