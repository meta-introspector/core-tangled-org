<script lang="ts">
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
			This repository's knot (<a
				class="typography-paragraph-small text-foreground-link-default hover:text-foreground-link-hover hover:underline focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-border-focus"
				href={`https://${knot}`}>{knot}</a
			>) needs an upgrade.
		</span>
	{/if}
</div>
