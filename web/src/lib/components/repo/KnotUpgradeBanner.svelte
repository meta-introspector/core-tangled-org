<script lang="ts">
	import type { ResolvedPathname } from "$app/types";
	import type { KnotInfo } from "$lib/components/repo/types";
	import Link from "$lib/components/ui/Link.svelte";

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
			This repository's knot (<Link size="small" href={`https://${knot}` as ResolvedPathname}
				>{knot}</Link
			>) needs an upgrade.
		</span>
	{/if}
</div>
