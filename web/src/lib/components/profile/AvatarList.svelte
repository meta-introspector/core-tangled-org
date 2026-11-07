<script module lang="ts">
	import type { Did, Handle } from "@atcute/lexicons/syntax";

	export interface AvatarPerson {
		did: Did;
		handle?: Handle;
	}
</script>

<script lang="ts">
	import Avatar, { type AvatarSize } from "#lib/components/ui/Avatar.svelte";
	import ProfilePopover from "#lib/components/profile/ProfilePopover.svelte";

	interface Props {
		people: AvatarPerson[];
		size?: AvatarSize;
		class?: string;
		// hovering an avatar opens a profile card; turn off inside a popover to
		// avoid nesting one hovercard within another
		popover?: boolean;
	}

	let { people, size = "regular", class: className, popover = true }: Props = $props();

	const MAX = 5;
	const Z = ["z-50", "z-40", "z-30", "z-20", "z-10"];

	const shown = $derived(people.slice(0, MAX));
	const overflow = $derived(Math.max(0, people.length - MAX));
</script>

<!-- the stacks sit in read-only lines ("3 users starred", "vouched for by"), so the
     avatars are pictures, not links; the hovercard still opens the profile card -->
{#snippet avatar(person: AvatarPerson)}
	<span class="flex" title={person.handle ?? person.did}>
		<Avatar did={person.did} handle={person.handle} {size} />
	</span>
{/snippet}

<div class="inline-flex items-center -space-x-xs pointer-coarse:space-x-0.75 {className ?? ''}">
	{#each shown as person, i (person.did)}
		<!-- the z-index lives on the flex child so earlier avatars stack on top -->
		<div class="relative flex {Z[i]}">
			{#if popover}
				<ProfilePopover identifier={person.did}>
					{@render avatar(person)}
				</ProfilePopover>
			{:else}
				{@render avatar(person)}
			{/if}
		</div>
	{/each}

	{#if overflow > 0}
		<span class="pl-md typography-paragraph-regular">+{overflow}</span>
	{/if}
</div>
