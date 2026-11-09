<script lang="ts">
	import { resolve } from "$app/paths";
	import Avatar from "#lib/components/ui/Avatar.svelte";
	import Button from "#lib/components/ui/Button.svelte";
	import RowLink from "#lib/components/ui/RowLink.svelte";
	import Users from "$icon/users";
	import FollowButton from "#lib/components/profile/FollowButton.svelte";
	import type { FollowChange, PersonData } from "#lib/components/profile/types.ts";
	import { createOptimisticCount } from "#lib/optimistic.svelte.ts";
	import Separator from "#lib/components/ui/Separator.svelte";
	import { formatCount, pluralize } from "#lib/format.ts";
	import { profileIdentifier } from "#lib/api/identity.ts";

	let {
		person,
		onFollow,
		followButton = true
	}: {
		person: PersonData;
		onFollow?: (change: FollowChange) => void;
		followButton?: boolean;
	} = $props();

	const identifier = $derived(profileIdentifier(person.handle, person.did));
	const profilePath = $derived(`/${identifier}`);

	const followerCount = createOptimisticCount({
		key: () => person.did,
		loaded: () => person.followers
	});

	const followed = (change: FollowChange) => {
		followerCount.adjust(change.delta);
		onFollow?.(change);
	};
</script>

<!-- a zero opens an empty list, so it stays plain text -->
{#snippet count(value: number, label: string, href: string)}
	{#if value > 0}
		<Button href={resolve(href as "/")} variant="ghost" size="small" class="px-xs"
			>{label}</Button
		>
	{:else}
		<span class="px-xs">{label}</span>
	{/if}
{/snippet}

<div
	data-testid="person"
	data-handle={person.handle}
	data-followers={followerCount.value}
	data-following={person.following}
	class="flex flex-col gap-md @compact:flex-row @compact:items-start @compact:justify-between"
>
	<div class="flex min-w-0 flex-1 items-center gap-md">
		<div class="flex size-24 shrink-0 items-center justify-center">
			<Avatar
				did={person.did}
				avatarCid={person.avatarCid}
				handle={person.handle}
				size="full"
				pixels={96}
			/>
		</div>

		<div class="flex min-w-0 flex-1 flex-col justify-around">
			<div class="flex max-w-full items-center gap-xs">
				<RowLink
					href={resolve(profilePath as "/")}
					class="max-w-full shrink-0 truncate font-semibold"
				>
					{identifier}
				</RowLink>
				{#if person.pronouns}
					<span class="min-w-0 truncate text-foreground-muted" title={person.pronouns}
						>{person.pronouns}</span
					>
				{/if}
			</div>
			{#if person.description}
				<p class="mb-xs line-clamp-1 wrap-break-word" title={person.description}>
					{person.description}
				</p>
			{/if}
			<div class="my-xs flex max-w-full items-center gap-2xs truncate text-foreground-subtle">
				<Users class="size-3.5 shrink-0" />
				{@render count(
					followerCount.value,
					pluralize(followerCount.value, "follower", "followers"),
					`${profilePath}?tab=followers`
				)}
				<Separator variant="dot" />
				{@render count(
					person.following ?? 0,
					`${formatCount(person.following)} following`,
					`${profilePath}?tab=following`
				)}
			</div>
		</div>
	</div>

	{#if !person.isSelf && followButton}
		<div class="w-full @compact:w-auto @compact:max-w-32">
			<FollowButton
				profileDid={person.did}
				initialRkey={person.viewerFollowRkey}
				onCommit={followed}
			/>
		</div>
	{/if}
</div>
