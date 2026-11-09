<script lang="ts">
	import type { Did, Handle } from "@atcute/lexicons/syntax";
	import { profileIdentifier } from "#lib/api/identity.ts";
	import { cn } from "tailwind-variants";
	import { resolve } from "$app/paths";
	import LinkIcon from "$icon/link";
	import MapPin from "$icon/map-pin";
	import UsersRound from "$icon/users-round";
	import type { ProfileRecord } from "#lib/api/records.ts";
	import Button from "#lib/components/ui/Button.svelte";
	import Dropdown from "#lib/components/ui/Dropdown.svelte";
	import DropdownItem from "#lib/components/ui/DropdownItem.svelte";
	import { profileLinkTarget } from "#lib/components/profile/profileLinks.ts";
	import { formatCount, pluralize } from "#lib/format.ts";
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
				const href = !target
					? undefined
					: target.external
						? target.href
						: resolve(target.href as "/");
				return { raw: link, label: target?.label, href, external: target?.external };
			})
	);
	const inlineLinks = $derived(links.slice(0, INLINE_LINKS));
	const overflowLinks = $derived(links.slice(INLINE_LINKS));
</script>

<!-- a zero opens an empty list, so it stays plain text -->
{#snippet count(value: number, label: string, href: string, withIcon = false)}
	{#if value > 0}
		<Button
			href={resolve(href as "/")}
			variant="ghost"
			size="small"
			icon={withIcon ? UsersRound : undefined}
			class={withIcon ? "pr-sm pl-2.25" : "px-sm"}>{label}</Button
		>
	{:else}
		<span
			class={[
				"inline-flex min-h-7 items-center gap-2xs",
				withIcon ? "pr-sm pl-2.25" : "px-sm"
			]}
		>
			{#if withIcon}
				<UsersRound class="size-3.5 shrink-0" aria-hidden="true" />
			{/if}
			{label}
		</span>
	{/if}
{/snippet}

<div
	class={cn(
		"flex max-w-full flex-wrap items-center justify-end-safe gap-2xs typography-paragraph-small",
		className
	)}
>
	<div class="flex items-center gap-2xs">
		<span class="flex" data-testid="followersCount" data-count={followers}>
			{@render count(
				followers,
				pluralize(followers, "follower", "followers"),
				followersHref ??
					`/${profileIdentifier(identity.handle, identity.did)}?tab=followers`,
				true
			)}
		</span>
		{#if following !== undefined}
			<span class="text-foreground-muted">·</span>
			<span class="flex" data-testid="followingCount" data-count={following}>
				{@render count(
					following,
					`${formatCount(following)} following`,
					followingHref ??
						`/${profileIdentifier(identity.handle, identity.did)}?tab=following`
				)}
			</span>
		{/if}
	</div>

	{#if profile.location}
		<div class="flex min-h-7 max-w-full min-w-0 items-center gap-2xs pr-2 pl-1.75">
			<MapPin class="size-3.5 shrink-0" aria-hidden="true" />
			<span class="max-w-48 min-w-0 truncate" title={profile.location}
				>{profile.location}</span
			>
		</div>
	{/if}

	{#if links.length > 0}
		<div class="flex max-w-full min-w-0 items-center gap-2xs">
			{#each inlineLinks as link (link.raw)}
				{#if link.href}
					<Button
						href={link.href}
						title={link.raw}
						rel={link.external ? "me nofollow" : undefined}
						variant="ghost"
						size="small"
						icon={LinkIcon}
						class="min-w-0"
					>
						<span class="max-w-48 min-w-0 truncate">{link.label}</span>
					</Button>
				{:else}
					<span
						title={link.raw}
						class="inline-flex min-h-7 min-w-0 items-center gap-2xs pr-2 pl-1.75 typography-paragraph-small"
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
								href={link.href}
								rel={link.external ? "me nofollow" : undefined}
								disabled={!link.href}
								title={link.raw}
								class="max-w-72 [&_svg]:shrink-0 [&>span]:w-full [&>span]:justify-start"
							>
								<span class="min-w-0 truncate">{link.label ?? link.raw}</span>
							</DropdownItem>
						{/each}
					</Dropdown>
				</div>
			{/if}
		</div>
	{/if}
</div>
