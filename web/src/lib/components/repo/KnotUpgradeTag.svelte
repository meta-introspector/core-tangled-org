<script lang="ts">
	import TriangleAlert from "$icon/triangle-alert";
	import type { KnotUpgradeReason } from "#lib/components/repo/types.ts";
	import Hovercard from "#lib/components/ui/Hovercard.svelte";
	import Tag from "#lib/components/ui/Tag.svelte";

	interface Props {
		reason: KnotUpgradeReason;
		knot: string;
	}
	let { reason, knot }: Props = $props();
	const copy: Record<KnotUpgradeReason, string> = {
		"foster-knot": "needs an upgrade."
	};

	let card = $state<Hovercard>();
</script>

<div class="@container flex min-w-6 flex-1 items-center">
	<Hovercard bind:this={card} content={details} align="bottom-left" cardClass="w-80 p-md">
		<button
			type="button"
			class="flex cursor-pointer rounded-full"
			onclick={() => card?.toggle()}
			data-testid="knotUpgradeTag"
		>
			<Tag color="warning" icon={TriangleAlert} class="@max-[8rem]:px-1.5">
				<span class="@max-[8rem]:sr-only">Needs upgrade</span>
			</Tag>
		</button>
	</Hovercard>
</div>

{#snippet details()}
	<div class="flex flex-col gap-2xs">
		<p class="typography-paragraph-regular font-medium">Knot needs an upgrade</p>
		<p class="typography-paragraph-small text-foreground-muted">
			This repository's knot
			{#if knot}
				(<span class="dark:text-foreground-default">{knot}</span>)
			{/if}
			{copy[reason]}
		</p>
	</div>
{/snippet}
