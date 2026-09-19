<script lang="ts">
	import Card, { type CardVariants } from "$lib/components/ui/Card.svelte";
	import TicketCardContent from "$lib/components/repo/tickets/TicketCardContent.svelte";
	import type { IssueSummary, PullSummary } from "$lib/components/repo/types";

	interface Props {
		ownerHandle: string;
		repoName: string;
		ticket: IssueSummary | PullSummary;
		isPull?: boolean;
		rounded?: CardVariants["rounded"];
		border?: CardVariants["border"];
		background?: CardVariants["background"];
	}

	let {
		ownerHandle,
		repoName,
		ticket,
		isPull = false,
		rounded = true,
		border = true,
		background = true
	}: Props = $props();
</script>

<Card {rounded} {border} {background}>
	<TicketCardContent {ownerHandle} {repoName} {ticket} {isPull} />
</Card>
