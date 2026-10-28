<script lang="ts">
	import { goto } from "$app/navigation";
	import { resolve } from "$app/paths";
	import ProfilePopover from "#lib/components/profile/ProfilePopover.svelte";
	import Button from "#lib/components/ui/Button.svelte";
	import User, { type UserVariants } from "#lib/components/ui/User.svelte";
	import { profileIdentifier } from "#lib/api/identity.ts";

	interface Props {
		name: string;
		email: string;
		did?: string;
		handle?: string;
		size?: UserVariants["size"];
		class?: string;
	}

	let { name, email, did, handle, size = "regular", class: className }: Props = $props();

	let profilePopover = $state<ProfilePopover>();

	const openAuthor = (did: string, handle: string) => {
		if (!profilePopover?.toggle()) goto(resolve(`/${profileIdentifier(handle, did)}` as "/"));
	};
</script>

{#if handle && did}
	{@const authorDid = did}
	{@const authorHandle = handle}
	<ProfilePopover
		bind:this={profilePopover}
		identifier={authorDid}
		class="-ml-2 max-w-[calc(100%+0.5rem)] {className}"
	>
		<Button
			variant="ghost"
			size="small"
			class="min-w-0 text-foreground-default"
			onclick={() => openAuthor(authorDid, authorHandle)}
		>
			<User did={authorDid} handle={authorHandle} {size} class="min-w-0" />
		</Button>
	</ProfilePopover>
{:else if handle}
	<User {did} {handle} {size} class="min-w-0 {className}" link />
{:else if name && email && !did}
	<User handle={name} {email} {size} class="min-w-0 {className}" link />
{:else}
	<User {did} handle={name} {size} class="min-w-0 {className}" />
{/if}
