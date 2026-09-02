<script lang="ts">
	import Card, { type CardVariants } from "$lib/components/ui/Card.svelte";
	import TicketCardContent from "$lib/components/repo/tickets/TicketCardContent.svelte";
	import type { IssueSummary, PullSummary } from "$lib/components/repo/types";

	interface Props {
		ownerHandle: string;
		repoName: string;
		ticket: IssueSummary | PullSummary;
		isPull?: boolean;
		border?: CardVariants["border"];
		shadow?: CardVariants["shadow"];
		background?: CardVariants["background"];
	}

	let {
		ownerHandle,
		repoName,
		ticket,
		isPull = false,
		border = true,
		shadow = false,
		background = true
	}: Props = $props();
</script>

<Card {border} {shadow} {background} padding="small">
	<TicketCardContent {ownerHandle} {repoName} {ticket} {isPull} />
</Card>
