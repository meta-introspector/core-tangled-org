<script lang="ts">
	import { resolve } from "$app/paths";
	import People from "$icon/people";
	import { formatCount, plural } from "#lib/format.ts";

	interface Props {
		actor: string;
		followers: number;
		following: number;
		class?: string;
	}

	let { actor, followers, following, class: className }: Props = $props();
</script>

<div
	class="my-xs flex max-w-full items-center gap-sm truncate typography-paragraph-small {className}"
>
	<span class="shrink-0"><People class="size-3.5" aria-hidden="true" /></span>
	<span>
		<a
			href={resolve(`/${actor}?tab=followers` as "/")}
			class="text-foreground-subtle no-underline hover:underline"
		>
			<span class="text-foreground-default">{formatCount(followers)}</span>
			{plural(followers, "follower", "followers")}
		</a>
	</span>
	<span class="ms-2xs">
		<a
			href={resolve(`/${actor}?tab=following` as "/")}
			class="text-foreground-subtle no-underline hover:underline"
		>
			<span class="text-foreground-default">{formatCount(following)}</span> following
		</a>
	</span>
</div>
