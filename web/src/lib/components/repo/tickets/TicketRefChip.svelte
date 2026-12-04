<script lang="ts">
	import { resolve } from "$app/paths";
	import type { TicketRefView } from "#lib/api/ticketRef.ts";
	import TicketRefCard from "#lib/components/repo/tickets/TicketRefCard.svelte";
	import TicketStatePill from "#lib/components/repo/tickets/TicketStatePill.svelte";
	import Hovercard from "#lib/components/ui/Hovercard.svelte";

	interface Props {
		ref: TicketRefView;
		href: string;
		label: string;
	}

	let { ref, href, label }: Props = $props();
</script>

<Hovercard align="top-left" cardClass="w-150 max-w-[calc(100vw-2rem)] rounded-sm">
	<a
		href={resolve(href as "/")}
		data-testid="ticketRefChip"
		class="inline-flex max-w-full min-w-0 items-baseline gap-2xs rounded-md bg-background-inset py-3xs ps-0.75 pe-xs leading-5 text-foreground-default no-underline transition-colors hover:bg-background-muted focus-visible:outline-2 focus-visible:outline-border-focus"
	>
		<TicketStatePill
			isPull={ref.isPull}
			state={ref.state}
			tone="subtle"
			iconOnly
			class="shrink-0 self-center rounded-[calc(var(--radius-md)-var(--spacing)*0.75)]"
		/>
		<span class="shrink-0">{label}</span>
		{#if ref.title.trim()}
			<span class="ms-2xs min-w-0 truncate">{ref.title}</span>
		{/if}
	</a>
	{#snippet content()}
		<TicketRefCard {ref} {href} {label} />
	{/snippet}
</Hovercard>
