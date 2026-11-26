<script lang="ts">
	import type { Did, Handle } from "@atcute/lexicons/syntax";
	import { profileIdentifier } from "#lib/api/identity.ts";
	import { dev } from "$app/env";
	import { page } from "$app/state";
	import type { Snippet } from "svelte";
	import Building2 from "$icon/building-2";
	import { createLoad } from "#lib/action.svelte.ts";
	import { listPublicMembers, viewerControlsOrganization } from "#lib/api/organizations.ts";
	import { createBobbinClient } from "#lib/api/client.ts";
	import { didOf } from "#lib/api/syntax.ts";
	import type { Moderation } from "#lib/api/moderationLabels.ts";
	import type { ProfileRecord } from "#lib/api/records.ts";
	import { getAuth } from "#lib/auth.svelte.ts";
	import ModerationNotice from "#lib/components/moderation/ModerationNotice.svelte";
	import { createModerationGate } from "#lib/components/moderation/gate.svelte.ts";
	import FollowButton from "#lib/components/profile/FollowButton.svelte";
	import { PinnedEdit, setPinnedEdit } from "#lib/components/profile/pinnedEdit.svelte.ts";
	import ProfileBio from "#lib/components/profile/ProfileBio.svelte";
	import ProfileMoreMenu from "#lib/components/profile/ProfileMoreMenu.svelte";
	import ProfileSocialLinks from "#lib/components/profile/ProfileSocialLinks.svelte";
	import ProfileTabs from "#lib/components/profile/ProfileTabs.svelte";
	import type { ProfileCounts } from "#lib/components/profile/types.ts";
	import Avatar from "#lib/components/ui/Avatar.svelte";
	import { avatarUrl } from "#lib/avatar.ts";
	import Separator from "#lib/components/ui/Separator.svelte";
	import Card from "#lib/components/ui/Card.svelte";
	import LayerCard from "#lib/components/ui/LayerCard.svelte";
	import LayerCardPrimary from "#lib/components/ui/LayerCardPrimary.svelte";
	import { lightbox } from "#lib/lightbox.svelte.ts";

	interface Props {
		identity: { did: Did; handle: Handle };
		profile: ProfileRecord;
		counts: ProfileCounts;
		viewerFollowRkey?: string | null;
		activeTab: string;
		moderation?: Moderation;
		content: Snippet;
	}

	let { identity, profile, counts, viewerFollowRkey, activeTab, moderation, content }: Props =
		$props();

	const auth = getAuth();
	const controls = createLoad(async () => {
		const agent = auth.agent;
		if (!agent) return false;
		return viewerControlsOrganization(agent, didOf(identity.did));
	});

	const settingsVisible = createLoad(async () => {
		const agent = auth.agent;
		if (!agent) return false;
		if (await viewerControlsOrganization(agent, didOf(identity.did))) return true;
		if (!profile?.isOrganization) return false;
		const members = await listPublicMembers(
			createBobbinClient({ serviceUrl: auth.bobbinUrl }),
			didOf(identity.did)
		);
		return members.some((item) => item.subject === agent.sub);
	});

	const controlled = $derived(auth.currentDid === identity.did || controls.data === true);

	setPinnedEdit(
		new PinnedEdit(
			() => identity,
			() => controlled
		)
	);

	const gate = createModerationGate(
		() => moderation,
		() => controlled
	);

	const handleLabels = $derived(identity.handle.slice(1).split("."));

	const followersHref = $derived(
		`/${profileIdentifier(identity.handle, identity.did)}?${new URLSearchParams({
			tab: "followers",
			...(dev && page.url.searchParams.get("preview") === "organization"
				? { preview: "organization" }
				: {})
		})}`
	);
</script>

{#snippet gatedContent()}
	{#if gate.masked}
		<ModerationNotice {gate} />
	{:else}
		{@render content()}
	{/if}
{/snippet}

<ProfileTabs
	actor={profileIdentifier(identity.handle, identity.did)}
	active={activeTab}
	{counts}
	organization
	settings={controlled || settingsVisible.data === true}
	layered={activeTab === "overview"}
/>
{#if activeTab === "overview"}
	<LayerCard as="section" class="relative text-foreground-default">
		<div class="relative h-[calc(9.5rem-var(--layer-gap)-1px)]">
			<button
				type="button"
				class={[
					"absolute top-20 left-1/2 z-10 size-34 -translate-x-1/2 rounded-full sm:top-14.25",
					!gate.masked && "cursor-zoom-in"
				]}
				aria-label="View {identity.handle}'s avatar"
				disabled={gate.masked}
				onclick={(event) =>
					lightbox.show(
						[
							{
								src: avatarUrl(identity.did),
								alt: `${identity.handle}'s avatar`,
								origin: event.currentTarget,
								class: "aspect-square object-cover rounded-full!"
							}
						],
						0
					)}
			>
				<Avatar
					did={identity.did}
					handle={identity.handle}
					moderation={gate.moderation}
					size="full"
					pixels={136}
					loading="eager"
					class="bg-background-default"
				/>
			</button>
		</div>

		<LayerCardPrimary padding="none" class="static overflow-visible">
			<div
				class="flex flex-col items-center gap-md px-md pt-14 pb-2xl text-center max-sm:gap-2xl max-sm:pt-20.75 max-sm:pb-xl"
			>
				<div class="flex flex-col items-center gap-md">
					<h1 class="typography-heading-4 wrap-anywhere">
						<span class="whitespace-nowrap"
							><Building2
								class="mr-xs inline-block size-5 align-[-0.125em] text-foreground-subtle"
								aria-hidden="true"
							/>{identity.handle.slice(0, 1)}</span
						>{#each handleLabels as label, index (index)}{#if index > 0}.<wbr
								/>{/if}{label}{/each}
					</h1>

					{#if gate.masked}
						<ModerationNotice {gate} />
					{:else if profile.description}
						<ProfileBio
							text={profile.description}
							class="max-w-137 typography-paragraph-regular wrap-anywhere max-sm:self-stretch max-sm:text-left"
						/>
					{/if}
				</div>

				<div
					class="flex w-full items-center justify-between gap-2xs sm:absolute sm:top-24.25 sm:right-4 sm:w-auto"
				>
					<div class="min-w-23">
						<FollowButton profileDid={identity.did} initialRkey={viewerFollowRkey} />
					</div>
					<ProfileMoreMenu {identity} />
				</div>

				{#if !gate.masked}
					<ProfileSocialLinks
						{identity}
						{profile}
						followers={counts.followers}
						{followersHref}
						class="justify-center gap-xs max-sm:w-full max-sm:flex-col max-sm:items-start"
					/>
				{/if}
			</div>

			{#if !gate.masked}
				<Separator class="sm:hidden" />
				{@render content()}
			{/if}
		</LayerCardPrimary>
	</LayerCard>
{:else}
	<Card padding="none" class="overflow-hidden">
		{#if activeTab === "settings"}
			{@render content()}
		{:else}
			<div class="p-md">{@render gatedContent()}</div>
		{/if}
	</Card>
{/if}
