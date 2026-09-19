<script lang="ts">
	import { dev } from "$app/environment";
	import { page } from "$app/state";
	import type { Snippet } from "svelte";
	import UserRoundCog from "$icon/user-round-cog";
	import Warehouse from "$icon/warehouse";
	import type { ProfileRecord } from "$lib/api/records";
	import FollowButton from "$lib/components/profile/FollowButton.svelte";
	import { organizationManager } from "$lib/components/profile/organization/mock";
	import ProfileMoreMenu from "$lib/components/profile/ProfileMoreMenu.svelte";
	import ProfileSocialLinks from "$lib/components/profile/ProfileSocialLinks.svelte";
	import ProfileTabs from "$lib/components/profile/ProfileTabs.svelte";
	import type { ProfileCounts } from "$lib/components/profile/types";
	import Avatar from "$lib/components/ui/Avatar.svelte";
	import Separator from "$lib/components/ui/Separator.svelte";
	import Card from "$lib/components/ui/Card.svelte";
	import User from "$lib/components/ui/User.svelte";
	import ProfilePopover from "$lib/components/profile/ProfilePopover.svelte";

	interface Props {
		identity: { did: string; handle: string };
		profile: ProfileRecord;
		counts: ProfileCounts;
		viewerFollowRkey?: string | null;
		activeTab: string;
		content: Snippet;
	}

	let { identity, profile, counts, viewerFollowRkey, activeTab, content }: Props = $props();

	const blurLayers = [1.5, 2, 4, 6];

	const followersHref = $derived(
		`/${identity.handle}?${new URLSearchParams({
			tab: "followers",
			...(dev && page.url.searchParams.get("preview") === "organization"
				? { preview: "organization" }
				: {})
		})}`
	);
</script>

<ProfileTabs handle={identity.handle} active={activeTab} {counts} organization />
<Card padding="none" class="overflow-hidden">
	{#if activeTab === "overview"}
		<section class="relative text-foreground-default">
			<div
				class="relative h-38 border-b border-border-default bg-linear-to-b from-background-default to-background-muted dark:bg-background-default dark:bg-none"
			>
				<div
					class="absolute inset-3 grid grid-cols-[repeat(32,1.3125rem)] gap-x-2.5 gap-y-1.5 overflow-hidden mask-[linear-gradient(to_bottom,transparent_0%,black_100%)] opacity-35"
					aria-hidden="true"
				>
					{#each Array(160) as _, index (index)}
						<Avatar did={identity.did} size="regular" />
					{/each}
				</div>

				<div class="absolute inset-x-0 bottom-0 h-20 max-sm:hidden" aria-hidden="true">
					{#each blurLayers as strength, index (strength)}
						<div
							class="absolute inset-0"
							style={`backdrop-filter:blur(${strength}px);mask-image:linear-gradient(to bottom, transparent ${index * 25}%, black ${(index + 1) * 25}%)`}
						></div>
					{/each}
				</div>

				<Avatar
					did={identity.did}
					handle={identity.handle}
					size="full"
					class="absolute top-20.75 left-1/2 size-34 -translate-x-1/2 bg-background-default sm:top-15"
				/>
			</div>

			<div
				class="flex flex-col items-center gap-md px-md pt-14 pb-2xl text-center max-sm:items-start max-sm:gap-2xl max-sm:pt-20.75 max-sm:pb-xl max-sm:text-left"
			>
				<div class="flex flex-col items-center gap-md max-sm:items-start">
					<h1 class="flex items-center gap-xs typography-heading-4">
						<Warehouse class="size-5 text-foreground-subtle" aria-hidden="true" />
						{identity.handle}
					</h1>

					{#if profile.description}
						<p class="max-w-137 typography-paragraph-regular">{profile.description}</p>
					{/if}
				</div>

				<div
					class="flex w-full items-center justify-between gap-xs sm:absolute sm:top-25 sm:right-4 sm:w-auto"
				>
					<div class="min-w-23">
						<FollowButton profileDid={identity.did} initialRkey={viewerFollowRkey} />
					</div>
					<ProfileMoreMenu {identity} />
				</div>

				<div
					class="flex max-w-full flex-wrap items-center justify-center gap-sm typography-paragraph-small max-sm:-ml-1.5 max-sm:w-full max-sm:flex-col max-sm:items-start"
				>
					<span class="flex items-center gap-2xs px-2.5 py-2xs">
						<UserRoundCog class="size-3.5" aria-hidden="true" />
						<span>Managed by</span>
						<ProfilePopover did={organizationManager.did}>
							<User
								did={organizationManager.did}
								handle={organizationManager.handle}
								size="small"
								class="gap-2xs"
								link={true}
							/>
						</ProfilePopover>
					</span>
					<ProfileSocialLinks
						{identity}
						{profile}
						followers={counts.followers}
						{followersHref}
						class="max-sm:flex-col max-sm:items-start max-sm:gap-sm"
					/>
				</div>
			</div>

			<Separator class="sm:hidden" />
		</section>
		{@render content()}
	{:else}
		<div class="p-md">{@render content()}</div>
	{/if}
</Card>
