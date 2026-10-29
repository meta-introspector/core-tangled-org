<script lang="ts">
	import ProfilePopover from "#lib/components/profile/ProfilePopover.svelte";
	import User, { type UserVariants } from "#lib/components/ui/User.svelte";

	interface Props {
		name: string;
		email: string;
		did?: string;
		handle?: string;
		size?: UserVariants["size"];
		class?: string;
	}

	let { name, email, did, handle, size = "regular", class: className }: Props = $props();
</script>

{#if handle && did}
	<ProfilePopover identifier={did} class={className}>
		<User {did} {handle} {size} class="min-w-0" link />
	</ProfilePopover>
{:else if handle}
	<User {did} {handle} {size} class="min-w-0 {className}" link />
{:else if name && email && !did}
	<User handle={name} {email} {size} class="min-w-0 {className}" link />
{:else}
	<User {did} handle={name} {size} class="min-w-0 {className}" />
{/if}
