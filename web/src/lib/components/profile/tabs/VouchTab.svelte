<script lang="ts">
	import { isSample } from "#lib/components/ui/sample.ts";
	import { getAuth } from "#lib/auth.svelte.ts";
	import { createBobbinClient } from "#lib/api/client.ts";
	import { IdentityCache } from "#lib/api/identity.ts";
	import VouchCard from "#lib/components/profile/VouchCard.svelte";
	import Section from "#lib/components/ui/Section.svelte";
	import Error from "#lib/components/ui/Error.svelte";
	import EmptyState from "#lib/components/ui/EmptyState.svelte";
	import NetworkVouchesSkeleton from "#lib/components/profile/NetworkVouchesSkeleton.svelte";
	import { resolveVouches } from "#lib/components/profile/pages.ts";
	import { networkVouchesFor } from "#lib/components/profile/vouchBadge.svelte.ts";
	import type { VouchData } from "#lib/components/profile/types.ts";

	interface Props {
		did: string;
		isSelf: boolean;
		profileHandle: string;
	}

	let { did, isSelf, profileHandle }: Props = $props();

	const auth = getAuth();
	const profileLabel = $derived(isSelf ? "you" : profileHandle);
	let vouches = $state<VouchData[] | null>(null);
	let failed = $state(false);
	const inSample = isSample();

	$effect(() => {
		const agent = auth.agent;
		vouches = null;
		failed = false;
		if (inSample || !agent) return;

		let cancelled = false;
		const cache = new IdentityCache(createBobbinClient({ serviceUrl: auth.bobbinUrl }));
		networkVouchesFor(auth, did)
			.then(async (items) => {
				const resolved = await resolveVouches([...items], did, cache);
				if (!cancelled) vouches = resolved;
			})
			.catch(() => {
				if (!cancelled) failed = true;
			});
		return () => {
			cancelled = true;
		};
	});
</script>

{#if !auth.agent}
	<EmptyState message="Sign in to view the vouch network." />
{:else if failed}
	<Error label="Couldn't load the vouch network. Try again." />
{:else if vouches}
	<Section
		title="Vouches"
		empty={vouches.length === 0}
		emptyMessage="No vouches in your network yet."
		listClass="relative ml-xs mb-xs flex flex-col gap-xl border border-transparent px-md"
	>
		{#if vouches.length > 1}
			<div class="absolute inset-y-8 z-0 w-0.5 bg-border-default"></div>
		{/if}
		{#each vouches as vouch (vouch.uri)}
			<VouchCard {vouch} {profileLabel} />
		{/each}
	</Section>
{:else}
	<NetworkVouchesSkeleton />
{/if}
