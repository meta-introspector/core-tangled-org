<script lang="ts">
	import type { Did, Handle } from "@atcute/lexicons/syntax";
	import { profileIdentifier } from "#lib/api/identity.ts";
	import { cn } from "tailwind-variants";
	import { resolve } from "$app/paths";
	import LinkIcon from "$icon/link";
	import MapPin from "$icon/map-pin";
	import UsersRound from "$icon/users-round";
	import type { ProfileRecord } from "#lib/api/records.ts";
	import Link from "#lib/components/ui/Link.svelte";
	import Dropdown from "#lib/components/ui/Dropdown.svelte";
	import DropdownItem from "#lib/components/ui/DropdownItem.svelte";
	import { profileLinkTarget } from "#lib/components/profile/profileLinks.ts";
	import { formatCount, plural } from "#lib/format.ts";
	import { safeHref } from "#lib/safeHref.ts";

	interface Props {
		identity: { did: Did; handle: Handle };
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

	const INLINE_LINKS = 2;
	const links = $derived(
		[...new Set(profile.links ?? [])]
			.filter((link) => link.trim().length > 0 && safeHref(link) !== undefined)
			.map((link) => {
				const target = profileLinkTarget(link);
				const href =
					target && (target.external ? target.href : resolve(target.href as "/"));
				return { raw: link, target, href };
			})
	);
	const inlineLinks = $derived(links.slice(0, INLINE_LINKS));
	const overflowLinks = $derived(links.slice(INLINE_LINKS));
</script>

<div
	class={cn(
		"flex max-w-full flex-wrap items-start justify-end-safe gap-2xs typography-paragraph-small",
		className
	)}
>
	<div class="flex items-center gap-sm px-xs py-2xs">
		<UsersRound class="size-3.5 shrink-0" aria-hidden="true" />
		<Link
			data-testid="followersCount"
			data-count={followers}
			href={resolve(
				(followersHref ??
					`/${profileIdentifier(identity.handle, identity.did)}?tab=followers`) as "/"
			)}
			variant="inherit"
			size="small"
		>
			<span class="text-foreground-subtle">
				<span class="text-foreground-default">{formatCount(followers)}</span>
				{plural(followers, "follower", "followers")}
			</span>
		</Link>
		{#if following !== undefined}
			<Link
				data-testid="followingCount"
				data-count={following}
				href={resolve(
					(followingHref ??
						`/${profileIdentifier(identity.handle, identity.did)}?tab=following`) as "/"
				)}
				variant="inherit"
				size="small"
				class="ms-2xs"
			>
				<span class="text-foreground-subtle">
					<span class="text-foreground-default">{formatCount(following)}</span> following
				</span>
			</Link>
		{/if}
	</div>

	{#if profile.location}
		<div class="flex max-w-full min-w-0 items-center gap-xs px-xs py-2xs">
			<MapPin class="size-3.5 shrink-0" aria-hidden="true" />
			<span class="max-w-48 min-w-0 truncate" title={profile.location}
				>{profile.location}</span
			>
		</div>
	{/if}

	{#if links.length > 0}
		<div class="flex max-w-full min-w-0 items-center gap-2xs">
			{#each inlineLinks as link (link.raw)}
				{#if link.target?.external}
					<a
						href={link.target.href}
						title={link.raw}
						class="inline-flex min-w-0 items-center gap-2xs px-xs py-2xs typography-paragraph-small text-inherit select-none hover:underline focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-border-focus"
						target="_blank"
						rel="external nofollow me noopener noreferrer"
					>
						<LinkIcon class="size-3.5 shrink-0" aria-hidden="true" />
						<span class="max-w-48 min-w-0 truncate">{link.target.label}</span>
					</a>
				{:else if link.target}
					<a
						href={resolve(link.target.href as "/")}
						title={link.raw}
						class="inline-flex min-w-0 items-center gap-2xs px-xs py-2xs typography-paragraph-small text-inherit select-none hover:underline focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-border-focus"
					>
						<LinkIcon class="size-3.5 shrink-0" aria-hidden="true" />
						<span class="max-w-48 min-w-0 truncate">{link.target.label}</span>
					</a>
				{:else}
					<span
						title={link.raw}
						class="inline-flex min-w-0 items-center gap-2xs px-xs py-2xs typography-paragraph-small"
					>
						<LinkIcon class="size-3.5 shrink-0" aria-hidden="true" />
						<span class="max-w-48 min-w-0 truncate">{link.raw}</span>
					</span>
				{/if}
			{/each}

			{#if overflowLinks.length > 0}
				<div class="shrink-0">
					<Dropdown
						variant="button"
						buttonVariant="ghost"
						size="small"
						align="right"
						label="{overflowLinks.length} more {overflowLinks.length === 1
							? 'link'
							: 'links'}"
					>
						{#snippet trigger()}
							<LinkIcon class="size-3.5 shrink-0" aria-hidden="true" />
							<span class="whitespace-nowrap">{overflowLinks.length} more</span>
						{/snippet}
						{#each overflowLinks as link (link.raw)}
							<DropdownItem
								icon={LinkIcon}
								href={(link.target?.external
									? link.target.href
									: link.target && resolve(link.target.href as "/")) as
									"/" | undefined}
								target={link.target?.external ? "_blank" : undefined}
								rel={link.target?.external
									? "external nofollow me noopener noreferrer"
									: undefined}
								disabled={!link.target}
								title={link.raw}
								class="max-w-72 [&_svg]:shrink-0 [&>span]:w-full [&>span]:justify-start"
							>
								<span class="min-w-0 truncate"
									>{link.target?.label ?? link.raw}</span
								>
							</DropdownItem>
						{/each}
					</Dropdown>
				</div>
			{/if}
		</div>
	{/if}
</div>
