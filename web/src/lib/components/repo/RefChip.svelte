<script module lang="ts">
	import { tv } from "tailwind-variants";

	export const refChip = tv({
		base: "flex w-fit max-w-full min-w-0 items-center justify-center gap-2xs whitespace-nowrap"
	});
</script>

<script lang="ts">
	import type { ResolvedPathname } from "$app/types";
	import Button from "#lib/components/ui/Button.svelte";

	interface Props {
		ref: string;
		// where the ref opens, when the page beside it isn't already that place
		href?: ResolvedPathname;
		class?: string;
	}

	let { ref, href, class: className = "" }: Props = $props();

	const isCommit = $derived(/^[0-9a-f]{7,64}$/.test(ref));
	const label = $derived(isCommit ? ref.slice(0, 8) : ref);
</script>

{#snippet content()}
	<span class="shrink-0 text-foreground-muted">at{isCommit ? " commit" : ""}</span>
	<span title={ref} class="min-w-0 truncate text-foreground-default">{label}</span>
{/snippet}

{#if href}
	<Button variant="ghost" size="small" {href} class={refChip({ class: ["-mx-2", className] })}>
		{@render content()}
	</Button>
{:else}
	<div class={refChip({ class: className })}>
		{@render content()}
	</div>
{/if}
