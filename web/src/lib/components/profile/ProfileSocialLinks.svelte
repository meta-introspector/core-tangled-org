<script lang="ts">
	import { twMerge } from "tailwind-merge";
	import { resolve } from "$app/paths";
	import LinkIcon from "$icon/link";
	import MapPin from "$icon/map-pin";
	import UsersRound from "$icon/users-round";
	import type { ProfileRecord } from "#lib/api/records.ts";
	import Link from "#lib/components/ui/Link.svelte";
	import { isWebhookUrl as isHttpUrl } from "#lib/api/webhooks.ts";
	import { formatCount, pluralize } from "#lib/format.ts";
	import { safeHref } from "#lib/safeHref.ts";

	interface Props {
		identity: { handle: string };
		profile: ProfileRecord;
		followers: number;
		following?: number;
		followersHref?: string;
		followingHref?: string;
		class?: string;
	}

	let {
		identity,
		profile,
		followers,
		following,
		followersHref,
		followingHref,
		class: className
	}: Props = $props();

	const links = $derived(
		(profile.links ?? []).filter(
			(link) => link.trim().length > 0 && safeHref(link) !== undefined
		)
	);
	const linkLabel = (link: string) => {
		try {
			return new URL(link).hostname;
		} catch {
			return link;
		}
	};
</script>

<div
	class={twMerge(
		"flex max-w-full flex-wrap items-start justify-end-safe gap-2xs typography-paragraph-small",
		className
	)}
>
	<div class="flex items-center gap-xs px-xs py-2xs">
		<UsersRound class="size-3.5 shrink-0" aria-hidden="true" />
		<Link
			data-testid="followersCount"
			data-count={followers}
			href={resolve((followersHref ?? `/${identity.handle}?tab=followers`) as "/")}
			variant="inherit"
			size="small"
		>
			{pluralize(followers, "follower", "followers")}
		</Link>
		{#if following !== undefined}
			<span class="text-foreground-muted">·</span>
			<Link
				data-testid="followingCount"
				data-count={following}
				href={resolve((followingHref ?? `/${identity.handle}?tab=following`) as "/")}
				variant="inherit"
				size="small"
			>
				{formatCount(following)} following
			</Link>
		{/if}
	</div>

	{#if profile.location}
		<div class="flex items-center gap-xs px-xs py-2xs">
			<MapPin class="size-3.5 shrink-0" aria-hidden="true" />
			<span class="max-w-48 truncate">{profile.location}</span>
		</div>
	{/if}

	<!-- profile links come from any client, so only http and https can become an href -->
	{#each links as profileLink (profileLink)}
		{#if isHttpUrl(profileLink)}
			<a
				href={profileLink}
				class="inline-flex items-center gap-2xs px-xs py-2xs typography-paragraph-small text-inherit select-none hover:underline focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-border-focus"
				target="_blank"
				rel="external nofollow me noopener noreferrer"
			>
				<LinkIcon class="size-3.5 shrink-0" aria-hidden="true" />
				<span class="max-w-48 truncate">{linkLabel(profileLink)}</span>
			</a>
		{:else}
			<span class="inline-flex items-center gap-2xs px-xs py-2xs typography-paragraph-small">
				<LinkIcon class="size-3.5 shrink-0" aria-hidden="true" />
				<span class="max-w-48 truncate">{profileLink}</span>
			</span>
		{/if}
	{/each}
</div>
