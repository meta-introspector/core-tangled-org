<script lang="ts">
	import type { ResolvedPathname } from "$app/types";
	import type { KnotUpgradeReason } from "#lib/components/repo/types.ts";
	import Link from "#lib/components/ui/Link.svelte";

	interface Props {
		reason: KnotUpgradeReason;
		knot: string;
	}
	let { reason, knot }: Props = $props();
	const copy: Record<KnotUpgradeReason, string> = {
		"foster-knot": "needs an upgrade."
	};
</script>

<div
	class="flex flex-wrap items-center justify-center gap-xs border-b border-border-warning bg-background-subtle px-md py-2xs"
	role="status"
>
	<span class="typography-paragraph-small text-foreground-default">
		This repository's knot (<Link size="small" href={`https://${knot}` as ResolvedPathname}
			>{knot}</Link
		>) {copy[reason]}
	</span>
</div>
