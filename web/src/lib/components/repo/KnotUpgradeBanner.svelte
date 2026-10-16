<script lang="ts">
	import { link } from "$lib/components/ui/Link.svelte";
	import type { KnotInfo } from "$lib/components/repo/types";

	interface Props {
		reason: NonNullable<KnotInfo["needsUpgrade"]>;
		knot: string;
	}

	let { reason, knot }: Props = $props();
</script>

<div
	class="flex flex-wrap items-center justify-center gap-xs border-b border-border-warning bg-background-subtle px-md py-2xs"
	role="status"
>
	{#if reason === "liar-knot"}
		<span class="typography-paragraph-small text-foreground-default">
			This repository's knot (<a class={link({ size: "small" })} href={`https://${knot}`}
				>{knot}</a
			>) needs an upgrade.
		</span>
	{/if}
</div>
