<script lang="ts">
	import { cn } from "tailwind-variants";
	import ColorBall from "#lib/components/ui/ColorBall.svelte";
	import Tag from "#lib/components/ui/Tag.svelte";
	import { labelChip, labelLink } from "#lib/components/repo/LabelSummary.svelte";
	import type { Label } from "#lib/components/repo/LabelPanel.svelte";

	interface Props {
		labels: Label[];
		compact?: boolean;
	}

	let { labels, compact = false }: Props = $props();

	let row = $state<HTMLElement>();
	let more = $state<HTMLElement>();
	const chips: HTMLElement[] = $state([]);
	const widths: number[] = [];
	let moreWidth = 0;
	let shown = $state(Infinity);

	const hidden = $derived(labels.slice(shown));

	const fit = () => {
		if (!row) return;
		chips.forEach((chip, index) => {
			const width = chip?.getBoundingClientRect().width ?? 0;
			if (width > 0) widths[index] = width;
		});
		const measuredMore = more?.getBoundingClientRect().width ?? 0;
		if (measuredMore > 0) moreWidth = measuredMore;
		if (labels.some((_, index) => !widths[index])) return;
		const gap = parseFloat(getComputedStyle(row).columnGap) || 0;
		const available = row.clientWidth;
		const all = widths.slice(0, labels.length).reduce((sum, width) => sum + width + gap, -gap);
		if (all <= available) {
			shown = labels.length;
			return;
		}
		const budget = available - (moreWidth || 32) - gap;
		let used = -gap;
		let count = 0;
		for (const width of widths.slice(0, labels.length)) {
			if (used + gap + width > budget) break;
			used += gap + width;
			count++;
		}
		shown = count;
	};

	$effect(() => {
		const node = row;
		if (!node) return;
		void labels;
		widths.length = 0;
		shown = Infinity;
		const observer = new ResizeObserver(fit);
		observer.observe(node);
		return () => observer.disconnect();
	});

	$effect(() => {
		const node = more;
		if (!node) return;
		const observer = new ResizeObserver(fit);
		observer.observe(node);
		return () => observer.disconnect();
	});
</script>

<span
	bind:this={row}
	data-testid="ticketLabels"
	style:--labels-min="calc({labels.length} * 0.375rem + 2.75rem)"
	class={[
		"flex min-w-0 items-center gap-2xs max-sm:overflow-hidden sm:flex-wrap",
		compact ? "max-sm:min-w-(--labels-min) max-sm:flex-1" : "max-sm:w-full"
	]}
>
	{#each labels as label, index (label.key)}
		<span bind:this={chips[index]} class={["flex shrink-0", index >= shown && "max-sm:hidden"]}>
			{#if label.href}
				<Tag href={label.href} size="regular" class={cn(labelLink, "whitespace-nowrap")}>
					<ColorBall color={label.color} />
					<span>{label.name}</span>
				</Tag>
			{:else}
				<span class={labelChip({ class: "whitespace-nowrap" })}>
					<ColorBall color={label.color} />
					<span>{label.name}</span>
				</span>
			{/if}
		</span>
	{/each}
	{#if hidden.length > 0}
		<span
			bind:this={more}
			title={hidden.map((label) => label.name).join(", ")}
			class={labelChip({ class: "shrink-0 whitespace-nowrap sm:hidden" })}
		>
			<span class="flex items-center -space-x-0.5">
				{#each hidden as label (label.key)}
					<ColorBall color={label.color} class="ring-1 ring-background-default" />
				{/each}
			</span>
			+{hidden.length}
		</span>
	{/if}
</span>
