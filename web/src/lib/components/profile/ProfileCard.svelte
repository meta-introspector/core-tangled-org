<script lang="ts">
	import FollowButton from "$lib/components/profile/FollowButton.svelte";
	import VouchButton from "$lib/components/profile/VouchButton.svelte";
	import NetworkVouches from "$lib/components/profile/NetworkVouches.svelte";
	import ProfileEditForm from "$lib/components/profile/ProfileEditForm.svelte";
	import FollowerFollowing from "$lib/components/profile/FollowerFollowing.svelte";
	import MapPin from "$icon/map-pin";
	import Link from "$icon/link";
	import Pencil from "$icon/pencil";
	import Rss from "$icon/rss";
	import Building2 from "$icon/building-2";
	import { resolve } from "$app/paths";
	import ReportItems from "$lib/components/moderation/ReportItems.svelte";
	import Avatar from "$lib/components/ui/Avatar.svelte";
	import Button from "$lib/components/ui/Button.svelte";
	import DropdownItem from "$lib/components/ui/DropdownItem.svelte";
	import MoreMenu from "$lib/components/ui/MoreMenu.svelte";
	import { getAuth } from "$lib/auth.svelte";
	import type { ProfileRecord } from "$lib/api/records";
	import type { DirectVouch, NetworkVouch } from "$lib/components/profile/types";

	interface Identity {
		did: string;
		handle: string;
	}

	interface Props {
		identity: Identity;
		profile: ProfileRecord | null;
		followers: number;
		following: number;
		viewerFollowRkey?: string | null;
		viewerVouch?: DirectVouch | null;
		networkVouches?: NetworkVouch[];
	}

	let {
		identity,
		profile,
		followers,
		following,
		viewerFollowRkey,
		viewerVouch = null,
		networkVouches = []
	}: Props = $props();

	const auth = getAuth();
	const isSelf = $derived(auth.currentDid === identity.did);
	const signedIn = $derived(Boolean(auth.currentDid));

	let editing = $state(false);
	let saved = $state<ProfileRecord | null>(null);
	const shown = $derived(saved ?? profile);

	const links = $derived((shown?.links ?? []).filter((l) => l.trim().length > 0));
	const blueskyUrl = $derived(shown?.bluesky ? `https://bsky.app/profile/${identity.did}` : null);
</script>

<div class="grid grid-cols-3 items-center gap-1 md:grid-cols-1">
	<div class="col-span-1 flex items-center justify-center">
		<div class="relative aspect-square w-3/4">
			<Avatar
				did={identity.did}
				handle={identity.handle}
				size="full"
				class="absolute inset-0"
			/>
		</div>
	</div>

	<div class="col-span-2">
		<div class="flex flex-row flex-nowrap items-center gap-2">
			{#if shown?.isOrganization}
				<span class="shrink-0" title="Organization">
					<Building2 class="size-5" aria-hidden="true" />
					<span class="sr-only">Organization</span>
				</span>
			{/if}
			<h1 title={identity.handle} class="min-w-0 truncate typography-heading-4 font-bold">
				{identity.handle}
			</h1>
			{#if shown?.pronouns}
				<p class="shrink-0 whitespace-nowrap text-foreground-muted">{shown.pronouns}</p>
			{/if}
		</div>
		<div class="md:hidden">
			<FollowerFollowing handle={identity.handle} {followers} {following} />
		</div>
	</div>

	<div class="col-span-3 md:col-span-full">
		{#if editing}
			<ProfileEditForm
				profile={shown}
				onSaved={(record) => {
					saved = record;
					editing = false;
				}}
				onCancel={() => (editing = false)}
			/>
		{:else}
			<div class="space-y-2 typography-paragraph-small">
				{#if shown?.description}
					<p class="pb-4 typography-paragraph-large md:pb-2">{shown.description}</p>
				{/if}

				<div class="hidden md:block">
					<FollowerFollowing handle={identity.handle} {followers} {following} />
				</div>

				{#if shown?.location || links.length > 0 || blueskyUrl}
					<div class="mb-2 flex max-w-full flex-col gap-2 truncate">
						{#if shown?.location}
							<div class="flex items-center gap-2">
								<span class="shrink-0"
									><MapPin class="size-4" aria-hidden="true" /></span
								>
								<span>{shown.location}</span>
							</div>
						{/if}
						{#if blueskyUrl}
							<div class="flex items-center gap-2">
								<span class="shrink-0"
									><Link class="size-4" aria-hidden="true" /></span
								>
								<a
									href={blueskyUrl}
									target="_blank"
									rel="external noopener noreferrer"
									class="truncate no-underline hover:underline"
									>{identity.handle}</a
								>
							</div>
						{/if}
						{#each links as link, index (index)}
							<div class="flex items-center gap-2">
								<span class="shrink-0"
									><Link class="size-4" aria-hidden="true" /></span
								>
								<a
									href={link}
									target="_blank"
									rel="external nofollow me noopener noreferrer"
									class="truncate no-underline hover:underline">{link}</a
								>
							</div>
						{/each}
					</div>
				{/if}

				<div class="my-2 flex items-center gap-2">
					{#if isSelf}
						<Button
							variant="default"
							class="w-full gap-2"
							onclick={() => (editing = true)}
							insetShadow={true}
						>
							<Pencil class="size-3" aria-hidden="true" />
							Edit
						</Button>
					{:else}
						<div class="w-full">
							<FollowButton
								profileDid={identity.did}
								initialRkey={viewerFollowRkey}
							/>
						</div>
					{/if}
					<MoreMenu
						label={`More actions for @${identity.handle}`}
						buttonVariant="default"
						insetShadow={true}
					>
						<DropdownItem
							icon={Rss}
							href={resolve(`/${identity.handle}/feed.atom` as "/")}
						>
							Atom feed
						</DropdownItem>
						<ReportItems authorDid={identity.did} authorHandle={identity.handle} />
					</MoreMenu>
				</div>

				{#if (!isSelf && signedIn) || networkVouches.length > 0}
					<div class="my-2 flex flex-col gap-2">
						{#if !isSelf}
							<VouchButton
								profileDid={identity.did}
								profileLabel={identity.handle}
								initialVouch={viewerVouch}
								{networkVouches}
							/>
						{/if}
						{#if networkVouches.length > 0}
							<NetworkVouches
								subjectHandle={identity.handle}
								vouches={networkVouches}
							/>
						{/if}
					</div>
				{/if}
			</div>
		{/if}
	</div>
</div>
