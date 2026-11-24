<script lang="ts">
	import Card, { type CardVariants } from "#lib/components/ui/Card.svelte";
	import TicketCardContent from "#lib/components/repo/tickets/TicketCardContent.svelte";
	import ModerationNotice from "#lib/components/moderation/ModerationNotice.svelte";
	import { createAuthorGate } from "#lib/components/moderation/gate.svelte.ts";
	import type { IssueSummary, PipelineSummary, PullSummary } from "#lib/components/repo/types.ts";

	interface Props {
		ownerHandle: string;
		repoName: string;
		ticket: IssueSummary | PullSummary;
		isPull?: boolean;
		pipeline?: PipelineSummary;
		rounded?: CardVariants["rounded"];
		border?: CardVariants["border"];
		background?: CardVariants["background"];
	}

	let {
		ownerHandle,
		repoName,
		ticket,
		isPull = false,
		pipeline,
		rounded = true,
		border = true,
		background = true
	}: Props = $props();

	const gate = createAuthorGate(
		() => ticket.moderation,
		() => ticket.authorDid,
		() => ticket.uri
	);
</script>

<Card
	data-testid="ticketRow"
	data-rkey={ticket.rkey}
	{rounded}
	{border}
	{background}
	class="@container"
>
	{#if gate.masked}
		<ModerationNotice {gate} size="regular" />
	{:else}
		<TicketCardContent {ownerHandle} {repoName} {ticket} {isPull} {pipeline} />
	{/if}
</Card>
