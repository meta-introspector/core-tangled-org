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
	import TabPanel from "$lib/components/ui/TabPanel.svelte";
	import User from "$lib/components/ui/User.svelte";
	import ProfilePopover from "../ProfilePopover.svelte";

	interface Props {
		identity: { did: string; handle: string };
		profile: ProfileRecord;
		counts: ProfileCounts;
		viewerFollowRkey?: string | null;
		activeTab: string;
		content: Snippet;
	}

	let { identity, profile, counts, viewerFollowRkey, activeTab, content }: Props = $props();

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
<TabPanel as="div" padded={false} class="overflow-hidden">
	{#if activeTab === "overview"}
		<section class="text-foreground-default">
			<div
				class="relative h-38 border-b border-border-default bg-linear-to-b from-background-default to-background-muted dark:bg-background-default dark:bg-none"
			>
				<div
					class="absolute inset-3 grid grid-cols-[repeat(32,1.3125rem)] gap-x-2.5 gap-y-1.5 overflow-hidden mask-[radial-gradient(ellipse_at_90%_100%,black_20%,transparent_82%)] opacity-35"
					aria-hidden="true"
				>
					{#each Array(160) as _, index (index)}
						<Avatar did={identity.did} size="regular" />
					{/each}
				</div>

				<div class="absolute top-2 right-2 flex items-center gap-2 sm:top-25 sm:right-4">
					<div class="min-w-23">
						<FollowButton profileDid={identity.did} initialRkey={viewerFollowRkey} />
					</div>
					<ProfileMoreMenu {identity} />
				</div>

				<Avatar
					did={identity.did}
					handle={identity.handle}
					size="full"
					class="absolute top-19 left-1/2 size-26 -translate-x-1/2 bg-background-default sm:top-15 sm:size-34"
				/>
			</div>

			<div class="flex flex-col items-center gap-4 px-4 pt-14 pb-8 text-center">
				<h1 class="flex items-center gap-2 typography-heading-4">
					<Warehouse class="size-5 text-foreground-subtle" aria-hidden="true" />
					{identity.handle}
				</h1>

				{#if profile.description}
					<p class="max-w-137 typography-paragraph-regular">{profile.description}</p>
				{/if}

				<div
					class="flex max-w-full flex-wrap items-center justify-center gap-3 typography-paragraph-small"
				>
					<span
						class="flex items-center gap-1 rounded-sm bg-background-subtle border border-border-subtle px-2.5 py-1"
					>
						<UserRoundCog class="size-4" aria-hidden="true" />
						<span>Managed by</span>
						<ProfilePopover did={organizationManager.did}>
							<User
								did={organizationManager.did}
								handle={organizationManager.handle}
								size="small"
								class="gap-1"
								link={true}
							/>
						</ProfilePopover>
					</span>
					<ProfileSocialLinks
						{identity}
						{profile}
						followers={counts.followers}
						{followersHref}
					/>
				</div>
			</div>
		</section>
		{@render content()}
	{:else}
		<div class="p-6">{@render content()}</div>
	{/if}
</TabPanel>
