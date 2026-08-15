<script module lang="ts">
	export interface AvatarPerson {
		did: string;
		handle?: string;
	}
</script>

<script lang="ts">
	import { routePath } from "$lib/routes";
	import Avatar, { type AvatarSize } from "$lib/components/ui/Avatar.svelte";
	import ProfilePopover from "./ProfilePopover.svelte";

	interface Props {
		people: AvatarPerson[];
		size?: AvatarSize;
		class?: string;
		// a pointer over an avatar opens a profile card. Turn this off inside a popover, so a
		// hovercard does not appear inside another hovercard.
		popover?: boolean;
	}

	let { people, size = "regular", class: className, popover = true }: Props = $props();

	const MAX = 5;
	const Z = ["z-50", "z-40", "z-30", "z-20", "z-10"];

	const shown = $derived(people.slice(0, MAX));
	const overflow = $derived(Math.max(0, people.length - MAX));
</script>

{#snippet avatarLink(person: AvatarPerson)}
	<a href={routePath(`/${person.handle ?? person.did}`)} title={person.handle ?? person.did}>
		<Avatar did={person.did} handle={person.handle} {size} />
	</a>
{/snippet}

<div class="inline-flex items-center -space-x-3 {className ?? ''}">
	{#each shown as person, i (person.did)}
		<!-- this code sets the z-index on the flex child, so earlier avatars stack on top -->
		<div class="relative inline-block {Z[i]}">
			{#if popover}
				<ProfilePopover did={person.did}>
					{@render avatarLink(person)}
				</ProfilePopover>
			{:else}
				{@render avatarLink(person)}
			{/if}
		</div>
	{/each}

	{#if overflow > 0}
		<span class="pl-4 text-sm">+{overflow}</span>
	{/if}
</div>
