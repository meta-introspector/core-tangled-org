<script lang="ts">
	import type { Snippet } from "svelte";
	import { prefersReducedMotion } from "svelte/motion";
	import { resolve } from "$app/paths";
	import ArrowUpRight from "$icon/arrow-up-right";
	import Button from "#lib/components/ui/Button.svelte";
	import Skeleton from "#lib/components/ui/Skeleton.svelte";
	import Hovercard from "#lib/components/ui/Hovercard.svelte";
	import { profileCard } from "#lib/components/profile/ProfilePopover.samples.ts";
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

	type Status = "idle" | "loading" | "loaded" | "error";
	let status = $state<Status>("idle");
	let card = $state<ProfileCardData | null>(null);
	let networkVouches = $state<NetworkVouch[]>([]);
	let viewerVouch = $state<DirectVouch | null>(null);
	let requested = false;

	let hovercard = $state<Hovercard>();
	export const toggle = () => hovercard?.toggle() ?? false;

	const gate = createAuthorGate(
		() => card?.moderation,
		() => card?.did
	);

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
			card = await fetchProfileCard(ctx, { identifier, viewerDid });
			status = "loaded";
		} catch {
			status = "error";
			requested = false; // let a later hover retry
			return;
		}

		const agent = auth.agent;
		if (!agent || card.isSelf || !viewerDid) return;
		const cache = new IdentityCache(createBobbinClient({ serviceUrl: bobbinUrl }));
		const subjectDid = card.did;
		networkVouchesFor(auth, subjectDid)
			.then(async (items) => {
				viewerVouch = directVouch({ viewer: viewerDid, actor: subjectDid, vouches: items });
				networkVouches = (await resolveVouches([...items], subjectDid, cache))
					.filter((v) => v.direction === "incoming" && v.did !== viewerDid)
					.map((v) => ({ did: v.did, handle: v.handle, kind: v.kind }));
			})
			.catch(() => {
				networkVouches = [];
			});
	};
</script>

<Hovercard
	bind:this={hovercard}
	{disabled}
	{openDelay}
	class={className}
	cardClass="w-80 p-sm"
	onIntent={load}
>
	{#snippet content()}
		{#if status === "loaded" && gate.masked}
			<ModerationNotice {gate} />
		{:else}
			<Skeleton
				data={card}
				sample={profileCard}
				error={status === "error" || undefined}
				label="Loading profile"
			>
				{#snippet children(card)}
					{@const cardPath = profileIdentifier(card.handle, card.did)}
					<div class="flex flex-col gap-xs">
						<div class="flex items-center gap-xs">
							<div class="size-12 shrink-0">
								<VouchAvatar
									did={card.did}
									handle={card.handle}
									size="full"
									pixels={48}
								/>
							</div>
							<div class="min-w-0 flex-1">
								<p
									title={card.handle}
									class="truncate font-medium text-foreground-default"
								>
									{card.handle}
								</p>
								{#if card.pronouns}
									<p class="typography-paragraph-small text-foreground-muted">
										{card.pronouns}
									</p>
								{/if}
							</div>
							<Button
								href={resolve(`/${cardPath}` as "/")}
								variant="ghost"
								size="small"
								icon={ArrowUpRight}
								iconSide="right"
								class="-mr-1 shrink-0 text-foreground-muted hover:text-foreground-default"
							>
								View profile
							</Button>
						</div>

						{#if card.description}
							<p
								class="mt-3xs line-clamp-3 px-3xs typography-paragraph-small wrap-break-word"
							>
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
									<FollowButton
										profileDid={card.did}
										initialRkey={card.viewerFollowRkey}
									/>
								</div>
								{#if signedIn}
									<div class="flex-1">
										<VouchButton
											profileDid={card.did}
											profileLabel={card.handle}
											initialVouch={viewerVouch}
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
								<NetworkVouches vouches={networkVouches} popover={false} />
							</div>
						{/if}
					</div>
				{/snippet}
				{#snippet errorMessage()}
					<p class="py-md text-center typography-paragraph-small text-foreground-muted">
						Couldn't load profile.
					</p>
				{/snippet}
			</Skeleton>
		{/if}
	{/snippet}
	{@render children()}
</Hovercard>
