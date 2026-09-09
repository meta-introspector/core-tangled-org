<script lang="ts">
	import { resolve } from "$app/paths";
	import { dev } from "$app/environment";
	import { page } from "$app/state";
	import type { Snippet } from "svelte";
	import LinkIcon from "$icon/link";
	import Rss from "$icon/rss";
	import UserRoundCog from "$icon/user-round-cog";
	import UsersRound from "$icon/users-round";
	import Warehouse from "$icon/warehouse";
	import type { ProfileRecord } from "$lib/api/records";
	import Bluesky from "$lib/components/icons/Bluesky.svelte";
	import ReportItems from "$lib/components/moderation/ReportItems.svelte";
	import FollowButton from "$lib/components/profile/FollowButton.svelte";
	import { organizationManager } from "$lib/components/profile/organization/mock";
	import ProfileTabs from "$lib/components/profile/ProfileTabs.svelte";
	import type { ProfileCounts } from "$lib/components/profile/types";
	import Avatar from "$lib/components/ui/Avatar.svelte";
	import DropdownItem from "$lib/components/ui/DropdownItem.svelte";
	import MoreMenu from "$lib/components/ui/MoreMenu.svelte";
	import TabPanel from "$lib/components/ui/TabPanel.svelte";
	import { formatCount } from "$lib/format";
	import User from "$lib/components/ui/User.svelte";
	import Link from "$lib/components/ui/Link.svelte";

	interface Props {
		identity: { did: string; handle: string };
		profile: ProfileRecord;
		counts: ProfileCounts;
		viewerFollowRkey?: string | null;
		activeTab: string;
		content: Snippet;
	}

	let { identity, profile, counts, viewerFollowRkey, activeTab, content }: Props = $props();

	const links = $derived((profile.links ?? []).filter((link) => link.trim().length > 0));
	const followersHref = $derived(
		`/${identity.handle}?${new URLSearchParams({
			tab: "followers",
			...(dev && page.url.searchParams.get("preview") === "organization"
				? { preview: "organization" }
				: {})
		})}`
	);
	const linkLabel = (link: string) => {
		try {
			return new URL(link).hostname;
		} catch {
			return link;
		}
	};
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
					<MoreMenu label={`More actions for @${identity.handle}`}>
						<DropdownItem
							icon={Rss}
							href={resolve(`/${identity.handle}/feed.atom` as "/")}
						>
							Atom feed
						</DropdownItem>
						<ReportItems authorDid={identity.did} authorHandle={identity.handle} />
					</MoreMenu>
				</div>

				<Avatar
					did={identity.did}
					handle={identity.handle}
					size="full"
					class="absolute top-19 left-1/2 size-26 -translate-x-1/2 bg-background-default sm:top-15 sm:size-34"
				/>
			</div>

			<div class="flex flex-col items-center gap-4 px-4 pt-11 pb-8 text-center">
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
						class="flex items-center gap-1 rounded-sm bg-background-inset px-2.5 py-1"
					>
						<UserRoundCog class="size-4" aria-hidden="true" />
						<span>Managed by</span>
						<User
							did={organizationManager.did}
							handle={organizationManager.handle}
							size="small"
							class="gap-1"
						/>
					</span>
					<Link
						href={resolve(followersHref as "/")}
						class="px-2.5"
					>
						<UsersRound class="size-4" aria-hidden="true" />
						{formatCount(counts.followers)} followers
					</Link>
					{#if profile.bluesky}
						<Link
							href={`https://bsky.app/profile/${identity.did}`}
							class="px-2.5"
							target="_blank"
							rel="external noopener noreferrer"
						>
							<Bluesky class="size-4" aria-hidden="true" />
							{identity.handle}
						</Link>
					{/if}
					{#each links as link (link)}
						<Link
							href={link}
							class="px-2.5"
							target="_blank"
							rel="external nofollow me noopener noreferrer"
						>
							<LinkIcon class="size-4 shrink-0" aria-hidden="true" />
							<span class="max-w-48 truncate">{linkLabel(link)}</span>
						</Link>
					{/each}
				</div>
			</div>
		</section>
		{@render content()}
	{:else}
		<div class="p-6">{@render content()}</div>
	{/if}
</TabPanel>
