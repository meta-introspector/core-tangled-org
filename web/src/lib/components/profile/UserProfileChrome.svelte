<script lang="ts">
	import type { Snippet } from "svelte";
	import Pencil from "$icon/pencil";
	import type { ProfileRecord } from "$lib/api/records";
	import { getAuth } from "$lib/auth.svelte";
	import FollowButton from "$lib/components/profile/FollowButton.svelte";
	import NetworkVouches from "$lib/components/profile/NetworkVouches.svelte";
	import ProfileEditForm from "$lib/components/profile/ProfileEditForm.svelte";
	import ProfileMoreMenu from "$lib/components/profile/ProfileMoreMenu.svelte";
	import ProfileSocialLinks from "$lib/components/profile/ProfileSocialLinks.svelte";
	import ProfileTabs from "$lib/components/profile/ProfileTabs.svelte";
	import VouchButton from "$lib/components/profile/VouchButton.svelte";
	import type { DirectVouch, NetworkVouch, ProfileCounts } from "$lib/components/profile/types";
	import Avatar from "$lib/components/ui/Avatar.svelte";
	import Button from "$lib/components/ui/Button.svelte";
	import TabPanel from "$lib/components/ui/TabPanel.svelte";

	interface Props {
		identity: { did: string; handle: string };
		profile: ProfileRecord | null;
		counts: ProfileCounts;
		viewerFollowRkey?: string | null;
		viewerVouch: DirectVouch | null;
		networkVouches: NetworkVouch[];
		activeTab: string;
		content: Snippet;
	}

	let {
		identity,
		profile,
		counts,
		viewerFollowRkey,
		viewerVouch,
		networkVouches,
		activeTab,
		content
	}: Props = $props();

	const auth = getAuth();
	const isSelf = $derived(auth.currentDid === identity.did);
	let editing = $state(false);
	let saved = $state<ProfileRecord | null>(null);
	const shown = $derived(saved ?? profile);
</script>

<ProfileTabs handle={identity.handle} active={activeTab} {counts} />
<TabPanel as="div" padded={false} class="overflow-hidden">
	{#if activeTab === "overview"}
		<section class="relative text-foreground-default">
			<div
				class="h-22.25 border-b border-border-default bg-linear-to-b from-background-default to-background-subtle dark:bg-background-default dark:bg-none"
			></div>
			<Avatar
				did={identity.did}
				handle={identity.handle}
				size="full"
				class="absolute top-6 left-1/2 size-32 -translate-x-1/2 bg-background-default sm:left-6 sm:translate-x-0"
			/>

			<h1
				title={identity.handle}
				class="max-w-full truncate px-6 pt-19.75 typography-heading-4 sm:absolute sm:top-10 sm:right-4 sm:left-43 sm:w-fit sm:px-0 sm:pt-0"
			>
				{identity.handle}
				{#if shown?.pronouns}
					<span
						class="ml-2 typography-paragraph-regular font-normal text-foreground-muted"
					>
						{shown.pronouns}
					</span>
				{/if}
			</h1>

			<div
				class="flex min-h-16 flex-col gap-4 px-6 pt-2 sm:ml-39 sm:flex-row sm:items-center sm:justify-between sm:gap-6 sm:px-4 sm:py-3"
			>
				{#if editing}
					<div class="w-full">
						<ProfileEditForm
							profile={shown}
							onSaved={(record) => {
								saved = record;
								editing = false;
							}}
							onCancel={() => (editing = false)}
						/>
					</div>
				{:else}
					{#if shown?.description}
						<p class="min-w-0 typography-paragraph-regular sm:pt-1">
							{shown.description}
						</p>
					{/if}
					{#if shown}
						<ProfileSocialLinks
							{identity}
							profile={shown}
							followers={counts.followers}
							following={counts.following}
							class="max-sm:order-3 max-sm:-ml-2.5 max-sm:flex-col max-sm:items-start max-sm:gap-2"
						/>
					{/if}
				{/if}

				<div
					class="flex items-center justify-between gap-2 max-sm:order-2 sm:absolute sm:top-9.25 sm:right-4 sm:justify-end"
				>
					<div class="flex items-center gap-2">
						{#if isSelf}
							<Button variant="default" icon={Pencil} onclick={() => (editing = true)}
								>Edit</Button
							>
						{:else}
							<div class="min-w-23">
								<FollowButton
									profileDid={identity.did}
									initialRkey={viewerFollowRkey}
								/>
							</div>
							<div class="sm:min-w-22.5">
								<VouchButton
									profileDid={identity.did}
									profileLabel={identity.handle}
									initialVouch={viewerVouch}
									{networkVouches}
									hideLabelOnMobile
								/>
							</div>
						{/if}
					</div>
					<ProfileMoreMenu {identity} />
				</div>
			</div>

			{#if networkVouches.length > 0}
				<div class="px-6 py-4 sm:ml-39 sm:px-4 sm:pt-0">
					<NetworkVouches subjectHandle={identity.handle} vouches={networkVouches} />
				</div>
			{/if}
		</section>
		<div class="p-4">{@render content()}</div>
	{:else}
		<div class="p-6">{@render content()}</div>
	{/if}
</TabPanel>
