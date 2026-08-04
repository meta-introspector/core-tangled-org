<script module lang="ts">
	export interface AvatarPerson {
		did: string;
		handle?: string;
	}
</script>

<script lang="ts">
	import { resolve } from "$app/paths";
	import Avatar, { type AvatarSize } from "$lib/components/ui/Avatar.svelte";

	interface Props {
		people: AvatarPerson[];
		size?: AvatarSize;
		class?: string;
	}

	let { people, size = "regular", class: className }: Props = $props();

	const MAX = 5;
	const Z = ["z-50", "z-40", "z-30", "z-20", "z-10"];

	const shown = $derived(people.slice(0, MAX));
	const overflow = $derived(Math.max(0, people.length - MAX));
</script>

<div class="inline-flex items-center -space-x-3 {className ?? ''}">
	{#each shown as person, i (person.did)}
		<!-- the z-index lives on the flex child so earlier avatars stack on top -->
		<div class="relative inline-block {Z[i]}">
			<a
				href={resolve(`/${person.handle ?? person.did}` as "/")}
				title={person.handle ?? person.did}
			>
				<Avatar did={person.did} handle={person.handle} {size} />
			</a>
		</div>
	{/each}

	{#if overflow > 0}
		<span class="pl-4 text-sm">+{overflow}</span>
	{/if}
</div>
