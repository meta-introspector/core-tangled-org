<script lang="ts">
	import type { TicketRefView } from "#lib/api/ticketRef.ts";
	import TicketRefCard from "#lib/components/repo/tickets/TicketRefCard.svelte";
	import { loadTicketRefView } from "#lib/components/repo/tickets/ticketRefs.ts";
	import Hovercard from "#lib/components/ui/Hovercard.svelte";
	import Spinner from "#lib/components/ui/Spinner.svelte";
	import type { TicketRefTarget } from "#lib/markup/ticketRef.ts";

	interface Props {
		anchor: HTMLAnchorElement;
		target: TicketRefTarget;
		href: string;
	}

	let { anchor, target, href }: Props = $props();

	let view = $state<Promise<TicketRefView | null>>();
</script>

<Hovercard
	align="top-left"
	class="inline"
	cardClass="w-150 max-w-[calc(100vw-2rem)] rounded-sm"
	onIntent={() => (view ??= loadTicketRefView(target))}
>
	<span class="contents" {@attach (slot) => void slot.append(anchor)}></span>
	{#snippet content()}
		{#await view}
			<Spinner class="m-sm size-4" />
		{:then ref}
			{#if ref}
				<TicketRefCard {ref} {href} label={target.label} />
			{:else}
				<p class="p-sm typography-paragraph-small text-foreground-muted">
					Couldn't show this preview.
				</p>
			{/if}
		{/await}
	{/snippet}
</Hovercard>
