<script lang="ts">
	import type { Snippet } from "svelte";
	import { resolve } from "$app/paths";
	import Hovercard from "$lib/components/ui/Hovercard.svelte";
	import Spinner from "$lib/components/ui/Spinner.svelte";
	import Avatar from "$lib/components/ui/Avatar.svelte";
	import FollowButton from "$lib/components/profile/FollowButton.svelte";
	import VouchButton from "$lib/components/profile/VouchButton.svelte";
	import NetworkVouches from "$lib/components/profile/NetworkVouches.svelte";
	import FollowerFollowing from "$lib/components/profile/FollowerFollowing.svelte";
	import { getAuth } from "$lib/auth.svelte";
	import { createBobbinClient } from "$lib/api/client";
	import { IdentityCache } from "$lib/api/identity";
	import { fetchProfileCard, fetchVouchesPage } from "$lib/components/profile/pages";
	import type { ProfileCardData, NetworkVouch } from "$lib/components/profile/types";

	interface Props {
		did: string;
		disabled?: boolean;
		openDelay?: number;
		class?: string;
		preview?: { card: ProfileCardData; networkVouches?: NetworkVouch[] };
		children: Snippet;
	}

	let {
		did,
		disabled = false,
		openDelay = 200,
		class: className,
		preview,
		children
	}: Props = $props();

	const auth = getAuth();

	// vouch button only renders when signed in
	const signedIn = $derived(Boolean(auth?.currentDid));

	type Status = "idle" | "loading" | "loaded" | "error";
	let status = $state<Status>("idle");
	let card = $state<ProfileCardData | null>(null);
	let networkVouches = $state<NetworkVouch[]>([]);
	let requested = false;

	const load = async () => {
		if (requested) return;

		if (preview) {
			requested = true;
			card = preview.card;
			networkVouches = preview.networkVouches ?? [];
			status = "loaded";
			return;
		}

		if (!auth) return;
		requested = true;
		status = "loading";

		const bobbinUrl = auth.bobbinUrl;
		const viewerDid = auth.currentDid ?? undefined;

		try {
			const ctx = createBobbinClient({ serviceUrl: bobbinUrl });
			card = await fetchProfileCard(ctx, { identifier: did, viewerDid });
			status = "loaded";
		} catch {
			status = "error";
			requested = false; // let a later hover retry
			return;
		}

		const agent = auth.agent;
		if (!agent || card.isSelf) return;
		const authedCtx = createBobbinClient({ serviceUrl: bobbinUrl, agent });
		const cache = new IdentityCache(createBobbinClient({ serviceUrl: bobbinUrl }));
		const subjectDid = card.did;
		fetchVouchesPage(authedCtx, { did: subjectDid, cache })
			.then((page) => {
				networkVouches = page.items
					.filter((v) => v.direction === "incoming" && v.did !== viewerDid)
					.map((v) => ({ did: v.did, handle: v.handle, kind: v.kind }));
			})
			.catch(() => {
				networkVouches = [];
			});
	};
</script>

<Hovercard {disabled} {openDelay} class={className} cardClass="w-80 p-3" onOpen={load}>
	{#snippet content()}
		{#if status === "loaded" && card}
			{@const cardHandle = card.handle}
			<div class="flex flex-col gap-2">
				<div class="flex items-center gap-2">
					<a href={resolve(`/${cardHandle}` as "/")} class="block size-12 shrink-0">
						<Avatar did={card.did} handle={cardHandle} size="full" />
					</a>
					<div class="min-w-0">
						<a
							href={resolve(`/${cardHandle}` as "/")}
							title={cardHandle}
							class="block truncate font-medium text-foreground-default hover:underline"
						>
							{cardHandle}
						</a>
						{#if card.pronouns}
							<p class="typography-paragraph-small text-foreground-muted">
								{card.pronouns}
							</p>
						{/if}
					</div>
				</div>

				{#if card.description}
					<p
						class="mt-0.5 line-clamp-3 px-0.5 typography-paragraph-small wrap-break-word"
					>
						{card.description}
					</p>
				{/if}

				<FollowerFollowing
					handle={cardHandle}
					followers={card.followers}
					following={card.following}
					class="my-1! px-1"
				/>

				{#if !card.isSelf}
					<div class="flex items-start gap-2">
						<div class="flex-1">
							<FollowButton
								profileDid={card.did}
								initialRkey={card.viewerFollowRkey}
							/>
						</div>
						{#if signedIn}
							<div class="flex-1">
								<VouchButton
									profileDid={card.did}
									profileLabel={cardHandle}
									initialVouch={card.viewerVouch}
									{networkVouches}
								/>
							</div>
						{/if}
					</div>
				{/if}

				{#if networkVouches.length > 0}
					<NetworkVouches
						subjectHandle={cardHandle}
						vouches={networkVouches}
						popover={false}
					/>
				{/if}
			</div>
		{:else if status === "error"}
			<p class="py-4 text-center typography-paragraph-small text-foreground-muted">
				Couldn't load profile.
			</p>
		{:else}
			<div class="flex items-center justify-center py-6 text-foreground-muted">
				<Spinner class="size-5" />
			</div>
		{/if}
	{/snippet}
	{@render children()}
</Hovercard>
