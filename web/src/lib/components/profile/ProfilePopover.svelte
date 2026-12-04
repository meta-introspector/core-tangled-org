<script lang="ts">
	import type { Snippet } from "svelte";
	import { prefersReducedMotion } from "svelte/motion";
	import { resolve } from "$app/paths";
	import Hovercard from "#lib/components/ui/Hovercard.svelte";
	import VouchAvatar from "#lib/components/profile/VouchAvatar.svelte";
	import FollowButton from "#lib/components/profile/FollowButton.svelte";
	import VouchButton from "#lib/components/profile/VouchButton.svelte";
	import NetworkVouches from "#lib/components/profile/NetworkVouches.svelte";
	import FollowerFollowing from "#lib/components/profile/FollowerFollowing.svelte";
	import ModerationNotice from "#lib/components/moderation/ModerationNotice.svelte";
	import { createAuthorGate } from "#lib/components/moderation/gate.svelte.ts";
	import { getAuth } from "#lib/auth.svelte.ts";
	import { createBobbinClient } from "#lib/api/client.ts";
	import { IdentityCache, profileIdentifier } from "#lib/api/identity.ts";
	import { fetchProfileCard, resolveVouches } from "#lib/components/profile/pages.ts";
	import { networkVouchesFor } from "#lib/components/profile/vouchBadge.svelte.ts";
	import { directVouch } from "#lib/components/profile/vouchRelationship.ts";
	import { revealItem } from "#lib/motion/reveal.ts";
	import { RAIL_DURATION, railEasing } from "#lib/motion/spring.ts";
	import type {
		DirectVouch,
		ProfileCardData,
		NetworkVouch
	} from "#lib/components/profile/types.ts";

	interface Props {
		identifier: string;
		disabled?: boolean;
		openDelay?: number;
		class?: string;
		preview?: { card: ProfileCardData; networkVouches?: NetworkVouch[] };
		children: Snippet;
	}

	let {
		identifier,
		disabled = false,
		openDelay = 600,
		class: className,
		preview,
		children
	}: Props = $props();

	const auth = getAuth();

	// vouch button only renders when signed in
	const signedIn = $derived(Boolean(auth?.currentDid));

	interface LoadedProfile {
		identifier: string;
		card: ProfileCardData;
		networkVouches: NetworkVouch[];
		viewerVouch: DirectVouch | null;
	}

	let loaded = $state<LoadedProfile>();
	const profile = $derived(loaded?.identifier === identifier ? loaded : undefined);
	const card = $derived(preview?.card ?? profile?.card);
	const networkVouches = $derived(
		preview ? (preview.networkVouches ?? []) : (profile?.networkVouches ?? [])
	);
	const lookup = $derived({ identifier, pending: undefined as Promise<boolean> | undefined });

	let hovercard = $state<Hovercard>();
	export const toggle = () => hovercard?.toggle() ?? false;

	const gate = createAuthorGate(
		() => card?.moderation,
		() => card?.did
	);

	const load = async (): Promise<boolean> => {
		if (card) return true;
		if (!auth) return false;

		const request = lookup;
		if (request.pending) return request.pending;

		const ctx = createBobbinClient({ serviceUrl: auth.bobbinUrl });
		const viewerDid = auth.currentDid ?? undefined;
		request.pending = fetchProfileCard(ctx, { identifier: request.identifier, viewerDid })
			.then((result) => {
				if (!result || request !== lookup) return false;
				loaded = {
					identifier: request.identifier,
					card: result,
					networkVouches: [],
					viewerVouch: null
				};
				if (auth.agent && !result.isSelf && viewerDid) {
					const entry = loaded;
					const subjectDid = result.did;
					networkVouchesFor(auth, subjectDid)
						.then(async (items) => {
							entry.viewerVouch = directVouch({
								viewer: viewerDid,
								actor: subjectDid,
								vouches: items
							});
							entry.networkVouches = (
								await resolveVouches([...items], subjectDid, new IdentityCache(ctx))
							)
								.filter((v) => v.direction === "incoming" && v.did !== viewerDid)
								.map((v) => ({ did: v.did, handle: v.handle, kind: v.kind }));
						})
						.catch(() => {
							entry.networkVouches = [];
						});
				}
				return true;
			})
			.finally(() => {
				request.pending = undefined;
			});
		return request.pending;
	};
</script>

{#snippet content()}
	{#if card && gate.masked}
		<ModerationNotice {gate} />
	{:else if card}
		{@const cardPath = profileIdentifier(card.handle, card.did)}
		<div class="flex flex-col gap-xs">
			<div class="flex items-center gap-xs">
				<a href={resolve(`/${cardPath}` as "/")} class="block size-12 shrink-0">
					<VouchAvatar did={card.did} handle={card.handle} size="full" pixels={48} />
				</a>
				<div class="min-w-0">
					<a
						href={resolve(`/${cardPath}` as "/")}
						title={card.handle}
						class="block truncate font-medium text-foreground-default hover:underline"
					>
						{card.handle}
					</a>
					{#if card.pronouns}
						<p class="typography-paragraph-small text-foreground-muted">
							{card.pronouns}
						</p>
					{/if}
				</div>
			</div>

			{#if card.description}
				<p class="mt-3xs line-clamp-3 px-3xs typography-paragraph-small wrap-break-word">
					{card.description}
				</p>
			{/if}

			<FollowerFollowing
				actor={cardPath}
				followers={card.followers}
				following={card.following}
				class="my-2xs! px-2xs"
			/>

			{#if !card.isSelf}
				<div class="flex items-start gap-xs">
					<div class="flex-1">
						<FollowButton profileDid={card.did} initialRkey={card.viewerFollowRkey} />
					</div>
					{#if signedIn}
						<div class="flex-1">
							<VouchButton
								profileDid={card.did}
								profileLabel={card.handle}
								initialVouch={profile?.viewerVouch ?? null}
								{networkVouches}
							/>
						</div>
					{/if}
				</div>
			{/if}

			{#if networkVouches.length > 0}
				<div
					in:revealItem={{
						duration: prefersReducedMotion.current ? 0 : RAIL_DURATION,
						easing: railEasing
					}}
				>
					<NetworkVouches subject={cardPath} vouches={networkVouches} popover={false} />
				</div>
			{/if}
		</div>
	{/if}
{/snippet}

{#key identifier}
	<Hovercard
		bind:this={hovercard}
		{disabled}
		{openDelay}
		class={className}
		cardClass="w-80 p-sm"
		canOpen={load}
		{content}
	>
		{@render children()}
	</Hovercard>
{/key}
