<script lang="ts">
	import { resolve } from "$app/paths";
	import Users from "$icon/users";
	import Button from "#lib/components/ui/Button.svelte";
	import Separator from "#lib/components/ui/Separator.svelte";
	import { formatCount, pluralize } from "#lib/format.ts";

	interface Props {
		actor: string;
		followers: number;
		following: number;
		class?: string;
	}

	let { actor, followers, following, class: className }: Props = $props();
</script>

<!-- a zero opens an empty list, so it stays plain text -->
{#snippet count(value: number, label: string, href: string)}
	{#if value > 0}
		<Button href={resolve(href as "/")} variant="ghost" size="small" class="-mx-2xs px-2xs"
			>{label}</Button
		>
	{:else}
		<span>{label}</span>
	{/if}
{/snippet}

<div
	class="my-xs flex max-w-full items-center gap-xs truncate typography-paragraph-small {className}"
>
	<span class="shrink-0"><Users class="size-3.5" aria-hidden="true" /></span>
	{@render count(
		followers,
		pluralize(followers, "follower", "followers"),
		`/${actor}?tab=followers`
	)}
	<span class="text-foreground-subtle"><Separator variant="dot" /></span>
	{@render count(following, `${formatCount(following)} following`, `/${actor}?tab=following`)}
</div>
